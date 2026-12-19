//! Mengendalikan Tailscale Funnel untuk MCP jarak jauh (mode normal + Tailscale).
//!
//! Flow12 tidak memasang Tailscale: pemasangannya butuh hak admin di semua
//! sistem operasi, jadi user memasangnya sendiri (UI menampilkan petunjuk dan
//! tombol ke halaman unduhan resmi). Yang dilakukan Flow12 setelah itu adalah
//! memakai program `tailscale` yang sudah ada: memeriksa status, membantu
//! login, dan menyalakan/mematikan Funnel ke port MCP lokal.
//!
//! Beda dengan cloudflared, Funnel bukan proses anak: konfigurasinya hidup di
//! `tailscaled`. Karena itu [`FunnelRunner`] menyamakan *konfigurasi* dengan
//! niat user, dan semua pemanggilan `tailscale` berjalan di thread terpisah
//! dengan batas waktu supaya putaran daemon (jadwal workflow) tidak tertahan.
//!
//! Flow12 tidak pernah menimpa konfigurasi serve/funnel milik orang lain di
//! port 443: kalau sudah terisi hal lain, tunnel gagal dengan pesan yang jelas.

use crate::tunnel::{Phase, TunnelState};
use crate::{cloudflared, remote};
use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DOWNLOAD_URL: &str = "https://tailscale.com/download";
const ADMIN_FEATURES_URL: &str = "https://login.tailscale.com/admin/settings/features";
const STATUS_TIMEOUT: Duration = Duration::from_secs(8);
const FUNNEL_TIMEOUT: Duration = Duration::from_secs(25);
const OFF_TIMEOUT: Duration = Duration::from_secs(15);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10);
/// Cukup lama untuk mengetik kata sandi di dialog sistem.
const GRANT_TIMEOUT: Duration = Duration::from_secs(120);
const RETRY_DELAY: Duration = Duration::from_secs(15);
const RECHECK: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------- menjalankan CLI

pub(crate) struct Out {
    pub ok: bool,
    pub timed_out: bool,
    /// stdout dan stderr digabung sesuai urutan datang.
    pub text: String,
}

fn pump(mut reader: impl Read + Send + 'static, sink: Arc<Mutex<Vec<u8>>>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            sink.lock().unwrap_or_else(|p| p.into_inner()).extend_from_slice(&buf[..n]);
        }
    })
}

/// Menjalankan `tailscale <args>` dan menghentikannya kalau melewati `timeout`.
pub(crate) fn run_cli(bin: &Path, args: &[&str], timeout: Duration) -> Result<Out, String> {
    let mut command = Command::new(bin);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cloudflared::hide_window(&mut command);
    let mut child = command.spawn().map_err(|e| format!("gagal menjalankan tailscale: {e}"))?;
    let sink = Arc::new(Mutex::new(Vec::new()));
    let readers: Vec<_> = [
        child.stdout.take().map(|r| pump(r, sink.clone())),
        child.stderr.take().map(|r| pump(r, sink.clone())),
    ]
    .into_iter()
    .flatten()
    .collect();
    let started = Instant::now();
    let (ok, timed_out) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (status.success(), false),
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                break (false, true);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => return Err(format!("gagal memeriksa tailscale: {e}")),
        }
    };
    for reader in readers {
        let _ = reader.join();
    }
    let text = String::from_utf8_lossy(&sink.lock().unwrap_or_else(|p| p.into_inner())).trim().to_string();
    Ok(Out { ok, timed_out, text })
}

pub fn locate() -> Option<PathBuf> {
    let name = if cfg!(windows) { "tailscale.exe" } else { "tailscale" };
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let mut direct: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        direct.push("/Applications/Tailscale.app/Contents/MacOS/Tailscale".into());
    } else if cfg!(target_os = "linux") {
        dirs.extend(["/usr/bin", "/usr/local/bin", "/usr/sbin"].map(PathBuf::from));
    } else if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(var) {
                dirs.push(PathBuf::from(base).join("Tailscale"));
            }
        }
    }
    dirs.iter().map(|d| d.join(name)).chain(direct).find(|p| p.is_file())
}

// ---------------------------------------------------------------- membaca keluaran

/// Hal yang menghalangi Funnel, dalam bentuk yang bisa dijelaskan ke user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NotInstalled,
    DaemonDown,
    NeedsLogin,
    Stopped,
    NeedsOperator,
    /// Funnel atau HTTPS belum diizinkan di akun Tailscale (tautan dari Tailscale kalau ada).
    AdminSetup(Option<String>),
    /// Port 443 sudah dipakai konfigurasi serve/funnel lain.
    Foreign,
    Other(String),
}

impl Problem {
    pub fn message(&self) -> String {
        match self {
            Problem::NotInstalled => "Tailscale belum terpasang, pasang dulu dari Pengaturan".into(),
            Problem::DaemonDown => {
                "Tailscale terpasang tapi belum berjalan; buka aplikasi Tailscale (di Linux: sudo systemctl start tailscaled)".into()
            }
            Problem::NeedsLogin => "Tailscale belum login; klik Masuk ke Tailscale di Pengaturan".into(),
            Problem::Stopped => "Tailscale sedang diputus; sambungkan lagi dari aplikasi Tailscale".into(),
            Problem::NeedsOperator => {
                "Tailscale belum mengizinkan akunmu mengendalikannya tanpa sudo. Jalankan sekali di terminal: sudo tailscale set --operator=$USER".into()
            }
            Problem::AdminSetup(url) => format!(
                "Funnel atau HTTPS belum diizinkan di akun Tailscale-mu. Aktifkan sekali di {}",
                url.as_deref().unwrap_or(ADMIN_FEATURES_URL)
            ),
            Problem::Foreign => {
                "Port HTTPS 443 di Tailscale sudah dipakai konfigurasi serve/funnel lain. Flow12 tidak menimpanya; kosongkan dulu dengan: tailscale funnel reset".into()
            }
            Problem::Other(text) => text.clone(),
        }
    }
}

/// Tautan `tailscale.com` pertama dalam teks (mis. halaman login atau pengaktifan Funnel).
pub fn extract_tailscale_url(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|word| {
        let url = word.trim_matches(|c: char| !c.is_ascii_graphic() || matches!(c, '"' | '\'' | '(' | ')' | ',' | '.'));
        let host = url.strip_prefix("https://")?.split('/').next()?;
        (host == "tailscale.com" || host.ends_with(".tailscale.com")).then(|| url.to_string())
    })
}

/// Hanya tautan https ke domain tailscale.com yang boleh dibuka dari UI.
pub fn is_tailscale_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.contains(['@', ':', ' ']) && (host == "tailscale.com" || host.ends_with(".tailscale.com"))
}

pub fn classify(text: &str) -> Problem {
    let lower = text.to_ascii_lowercase();
    if lower.contains("failed to connect to local") || lower.contains("is tailscale running") || lower.contains("tailscaled is not running") {
        Problem::DaemonDown
    } else if lower.contains("access denied") || lower.contains("--operator") || lower.contains("sudo tailscale") {
        Problem::NeedsOperator
    } else if lower.contains("not enabled") || lower.contains("login.tailscale.com/f/") {
        Problem::AdminSetup(extract_tailscale_url(text))
    } else {
        let last = text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("tailscale gagal tanpa pesan");
        Problem::Other(last.chars().take(300).collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeStatus {
    pub backend: String,
    pub dns_name: Option<String>,
    pub auth_url: Option<String>,
}

/// Dari `tailscale status --json`.
pub fn parse_status(text: &str) -> Result<NodeStatus, String> {
    let v: Value = serde_json::from_str(text.trim()).map_err(|e| format!("keluaran tailscale status tidak terbaca: {e}"))?;
    let non_empty = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    Ok(NodeStatus {
        backend: v["BackendState"].as_str().unwrap_or("").to_string(),
        dns_name: non_empty(v["Self"]["DNSName"].as_str()).map(|n| n.trim_end_matches('.').to_ascii_lowercase()),
        auth_url: non_empty(v["AuthURL"].as_str()),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunnelConfig {
    Empty,
    Ours,
    Foreign,
}

fn proxy_is(proxy: &str, port: u16) -> bool {
    let rest = proxy.split_once("://").map_or(proxy, |(_, r)| r);
    let hostport = rest.split('/').next().unwrap_or("");
    hostport
        .rsplit_once(':')
        .is_some_and(|(host, p)| matches!(host, "127.0.0.1" | "localhost" | "[::1]") && p.parse() == Ok(port))
}

/// Dari `tailscale funnel status --json`: kosong, sudah punya kita, atau milik hal lain.
pub fn parse_funnel(text: &str, port: u16) -> Result<FunnelConfig, String> {
    let text = text.trim();
    if text.is_empty() || text.starts_with("No serve config") {
        return Ok(FunnelConfig::Empty);
    }
    let v: Value = serde_json::from_str(text).map_err(|e| format!("keluaran tailscale funnel status tidak terbaca: {e}"))?;
    let has_tcp = v["TCP"].as_object().is_some_and(|m| !m.is_empty());
    let Some(web) = v["Web"].as_object().filter(|w| !w.is_empty()) else {
        return Ok(if has_tcp { FunnelConfig::Foreign } else { FunnelConfig::Empty });
    };
    let only_ours = web.values().all(|site| {
        site["Handlers"]
            .as_object()
            .is_some_and(|h| h.len() == 1 && h.get("/").and_then(|x| x["Proxy"].as_str()).is_some_and(|p| proxy_is(p, port)))
    });
    let public = v["AllowFunnel"].as_object().is_some_and(|m| m.values().any(|b| b.as_bool() == Some(true)));
    Ok(match (only_ours, public) {
        (true, true) => FunnelConfig::Ours,
        // Hanya milik kita tapi belum publik: aman untuk dinyalakan.
        (true, false) => FunnelConfig::Empty,
        (false, _) => FunnelConfig::Foreign,
    })
}

// ---------------------------------------------------------------- operasi

fn node_status(bin: &Path) -> Result<NodeStatus, Problem> {
    let out = run_cli(bin, &["status", "--json"], STATUS_TIMEOUT).map_err(Problem::Other)?;
    if out.timed_out {
        return Err(Problem::Other("tailscale status tidak menjawab".into()));
    }
    // Belum login tetap menghasilkan JSON (kadang dengan kode keluar bukan nol).
    match parse_status(&out.text) {
        Ok(node) => Ok(node),
        Err(parse_error) if out.ok => Err(Problem::Other(parse_error)),
        Err(_) => Err(classify(&out.text)),
    }
}

fn funnel_config(bin: &Path, port: u16) -> Result<FunnelConfig, Problem> {
    let out = run_cli(bin, &["funnel", "status", "--json"], STATUS_TIMEOUT).map_err(Problem::Other)?;
    if out.timed_out {
        return Err(Problem::Other("tailscale funnel status tidak menjawab".into()));
    }
    if !out.ok && !out.text.trim_start().starts_with('{') {
        return Err(classify(&out.text));
    }
    parse_funnel(&out.text, port).map_err(Problem::Other)
}

fn enable_funnel(bin: &Path, port: u16) -> Result<(), Problem> {
    let out = run_cli(bin, &["funnel", "--bg", &port.to_string()], FUNNEL_TIMEOUT).map_err(Problem::Other)?;
    if out.ok {
        return Ok(());
    }
    if out.timed_out {
        // Funnel yang belum diizinkan membuat perintah menunggu sambil menampilkan tautan pengaktifan.
        return Err(match classify(&out.text) {
            Problem::Other(_) => Problem::Other(format!("tailscale funnel tidak selesai dalam {} detik", FUNNEL_TIMEOUT.as_secs())),
            problem => problem,
        });
    }
    Err(classify(&out.text))
}

fn disable_funnel(bin: &Path) -> Result<(), Problem> {
    let out = run_cli(bin, &["funnel", "--https=443", "off"], OFF_TIMEOUT).map_err(Problem::Other)?;
    if out.ok {
        Ok(())
    } else {
        Err(classify(&out.text))
    }
}

/// Memastikan Funnel ke `port` menyala dan mengembalikan alamat publiknya.
fn ensure(bin: &Path, port: u16) -> Result<String, Problem> {
    let node = node_status(bin)?;
    match node.backend.as_str() {
        "Running" => {}
        "NeedsLogin" | "NoState" | "NeedsMachineAuth" => return Err(Problem::NeedsLogin),
        "Stopped" => return Err(Problem::Stopped),
        other => return Err(Problem::Other(format!("status Tailscale belum siap: {other}"))),
    }
    let host = node.dns_name.ok_or_else(|| Problem::Other("alamat mesin ini di Tailscale belum tersedia".into()))?;
    match funnel_config(bin, port)? {
        FunnelConfig::Ours => {}
        FunnelConfig::Foreign => return Err(Problem::Foreign),
        FunnelConfig::Empty => enable_funnel(bin, port)?,
    }
    Ok(host)
}

pub enum LoginOutcome {
    Done,
    Url(String),
}

/// Memulai login: mengembalikan tautan yang harus dibuka di browser, atau `Done` kalau sudah masuk.
/// Perintah `tailscale up` menunggu sampai user selesai di browser; di sini ia dihentikan
/// setelah tautannya didapat, dan `tailscaled` tetap menunggu login itu.
pub fn login(bin: &Path) -> Result<LoginOutcome, Problem> {
    let out = run_cli(bin, &["up"], LOGIN_TIMEOUT).map_err(Problem::Other)?;
    if out.ok {
        return Ok(LoginOutcome::Done);
    }
    if let Some(url) = extract_tailscale_url(&out.text) {
        return Ok(LoginOutcome::Url(url));
    }
    match node_status(bin) {
        Ok(node) if node.backend == "Running" => Ok(LoginOutcome::Done),
        Ok(node) => node.auth_url.map(LoginOutcome::Url).ok_or_else(|| classify(&out.text)),
        Err(_) => Err(classify(&out.text)),
    }
}


// ---------------------------------------------------------------- izin operator (Linux)

/// `OperatorUser` dari `tailscale debug prefs` (JSON). `None` kalau belum diatur.
pub fn parse_operator(text: &str) -> Option<String> {
    let v: Value = serde_json::from_str(text.trim()).ok()?;
    v["OperatorUser"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Nama akun yang aman dijadikan argumen perintah (tanpa spasi, tanda hubung di depan, dsb).
pub fn valid_user(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && !name.starts_with(['-', '.'])
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub fn current_user() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    ["USER", "LOGNAME"].iter().find_map(|k| std::env::var(k).ok()).filter(|n| valid_user(n))
}

/// Apakah akun ini sudah jadi operator Tailscale. Kalau tidak bisa dipastikan dianggap sudah:
/// kegagalan nyata tetap muncul dengan pesan yang jelas saat perintahnya dijalankan.
fn operator_ok(bin: &Path) -> bool {
    let Some(user) = current_user() else { return true };
    match run_cli(bin, &["debug", "prefs"], STATUS_TIMEOUT) {
        Ok(out) if out.ok => parse_operator(&out.text).as_deref() == Some(user.as_str()),
        _ => true,
    }
}

/// Menjalankan `tailscale set --operator=<akun>` lewat `pkexec`, yang memunculkan dialog kata sandi
/// sistem. Flow12 tidak pernah melihat kata sandinya.
pub fn grant_operator(bin: &Path) -> Result<(), String> {
    if !cfg!(target_os = "linux") {
        return Err("izin ini hanya diperlukan di Linux".into());
    }
    let user = current_user().ok_or("nama akunmu tidak terbaca; salin perintahnya dan jalankan di terminal")?;
    let pkexec = ["/usr/bin/pkexec", "/bin/pkexec"]
        .iter()
        .map(Path::new)
        .find(|p| p.exists())
        .ok_or("pkexec tidak ditemukan; salin perintahnya dan jalankan di terminal")?;
    let bin_text = bin.to_str().ok_or("lokasi tailscale tidak bisa dibaca")?;
    let flag = format!("--operator={user}");
    let out = run_cli(pkexec, &[bin_text, "set", &flag], GRANT_TIMEOUT)?;
    if out.timed_out {
        return Err("waktu habis menunggu kata sandi; coba lagi".into());
    }
    if out.ok {
        return Ok(());
    }
    let last = out.text.lines().rev().map(str::trim).find(|l| !l.is_empty());
    Err(match last {
        Some(line) => format!("izin tidak diberikan: {}", line.chars().take(200).collect::<String>()),
        None => "izin dibatalkan atau kata sandi salah".into(),
    })
}

// ---------------------------------------------------------------- status untuk UI

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub os: &'static str,
    pub installed: bool,
    pub path: Option<String>,
    /// `not_installed`, `daemon_down`, `needs_login`, `stopped`, `running`, atau `unknown`.
    pub state: &'static str,
    pub host: Option<String>,
    pub auth_url: Option<String>,
    /// Hal yang perlu dilakukan user sebelum Funnel bisa dinyalakan (kalau ada).
    pub problem: Option<String>,
    pub download_url: &'static str,
    /// Linux: akun ini sudah boleh mengendalikan Tailscale tanpa sudo. Di OS lain selalu true.
    pub operator_ok: bool,
    /// Nama akun Linux yang dipakai untuk izin operator (untuk ditampilkan di UI).
    pub user: Option<String>,
}

fn os_name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn status_of(bin: Option<&Path>) -> Status {
    let mut status = Status {
        os: os_name(),
        installed: bin.is_some(),
        path: bin.map(|p| p.display().to_string()),
        state: "not_installed",
        host: None,
        auth_url: None,
        problem: None,
        download_url: DOWNLOAD_URL,
        operator_ok: true,
        user: current_user(),
    };
    let Some(bin) = bin else { return status };
    match node_status(bin) {
        Ok(node) => {
            status.state = match node.backend.as_str() {
                "Running" => "running",
                "NeedsLogin" | "NoState" | "NeedsMachineAuth" => "needs_login",
                "Stopped" => "stopped",
                _ => "unknown",
            };
            status.host = node.dns_name;
            status.auth_url = node.auth_url;
            status.operator_ok = operator_ok(bin);
        }
        Err(problem) => {
            status.state = if problem == Problem::DaemonDown { "daemon_down" } else { "unknown" };
            status.problem = Some(problem.message());
        }
    }
    status
}

pub fn status() -> Status {
    status_of(locate().as_deref())
}

// ---------------------------------------------------------------- penyamaan niat

struct Applied {
    host: String,
    port: u16,
    generation: u64,
}

enum JobKind {
    Ensure { port: u16, generation: u64 },
    Stop,
}

struct Job {
    kind: JobKind,
    rx: Receiver<Result<String, Problem>>,
}

/// Menyamakan konfigurasi Funnel di Tailscale dengan `remote-access.json`.
/// Dipanggil tiap putaran daemon dan tidak pernah menunggu perintah `tailscale`.
pub struct FunnelRunner {
    bin_override: Option<PathBuf>,
    applied: Option<Applied>,
    job: Option<Job>,
    retry_at: Option<Instant>,
    checked: Instant,
    seen_generation: u64,
    last: Option<TunnelState>,
    retry_delay: Duration,
    recheck: Duration,
}

impl Default for FunnelRunner {
    fn default() -> Self {
        Self {
            bin_override: None,
            applied: None,
            job: None,
            retry_at: None,
            checked: Instant::now(),
            seen_generation: 0,
            last: None,
            retry_delay: RETRY_DELAY,
            recheck: RECHECK,
        }
    }
}

impl FunnelRunner {
    #[cfg(test)]
    pub(crate) fn for_test(bin: PathBuf, retry_delay: Duration, recheck: Duration) -> Self {
        let mut runner = Self::default();
        runner.bin_override = Some(bin);
        runner.retry_delay = retry_delay;
        runner.recheck = recheck;
        runner
    }

    /// Masih ada sesuatu yang harus dibereskan (Funnel menyala atau perintah sedang berjalan).
    pub fn engaged(&self) -> bool {
        self.applied.is_some() || self.job.is_some()
    }

    fn spawn(&mut self, kind: JobKind) {
        let (tx, rx) = mpsc::channel();
        let bin = self.bin_override.clone().or_else(locate);
        let work = match &kind {
            JobKind::Ensure { port, .. } => Some(*port),
            JobKind::Stop => None,
        };
        std::thread::spawn(move || {
            let result = match (bin, work) {
                (None, _) => Err(Problem::NotInstalled),
                (Some(bin), _) if !bin.exists() => Err(Problem::NotInstalled),
                (Some(bin), Some(port)) => ensure(&bin, port),
                (Some(bin), None) => disable_funnel(&bin).map(|()| String::new()),
            };
            let _ = tx.send(result);
        });
        self.job = Some(Job { kind, rx });
    }

    fn report(&mut self, state: TunnelState) -> Option<TunnelState> {
        self.last = Some(state.clone());
        Some(state)
    }

    fn set_host(root: &Path, host: Option<&str>) {
        if let Err(e) = remote::update(root, |a| a.set_public_host(host)) {
            tracing::warn!("alamat Tailscale belum bisa disimpan: {e}");
        }
    }

    fn clear_host(&self, root: &Path) {
        let Some(applied) = &self.applied else { return };
        let _ = remote::update(root, |a| {
            if a.public_host() == Some(applied.host.as_str()) {
                a.set_public_host(None)?;
            }
            Ok(())
        });
    }

    fn finish(&mut self, root: &Path, kind: JobKind, result: Result<String, Problem>) -> Option<TunnelState> {
        match (kind, result) {
            (JobKind::Ensure { port, generation }, Ok(host)) => {
                if self.applied.as_ref().map(|a| a.host.as_str()) != Some(host.as_str()) {
                    Self::set_host(root, Some(&host));
                }
                self.applied = Some(Applied { host: host.clone(), port, generation });
                self.checked = Instant::now();
                self.retry_at = None;
                tracing::info!("Funnel Tailscale aktif di {host}");
                self.report(TunnelState::new(Phase::Running, Some(host), None))
            }
            (JobKind::Ensure { .. }, Err(problem)) => {
                self.clear_host(root);
                self.applied = None;
                let message = problem.message();
                tracing::warn!("{message}");
                self.retry_at = Some(Instant::now() + self.retry_delay);
                self.report(TunnelState::new(Phase::Failed, None, Some(message)))
            }
            (JobKind::Stop, result) => {
                if let Err(problem) = result {
                    tracing::warn!("mematikan Funnel gagal: {}", problem.message());
                }
                self.clear_host(root);
                self.applied = None;
                self.last = None;
                tracing::info!("Funnel Tailscale dimatikan");
                None
            }
        }
    }

    /// `wanted`: user menyalakan tunnel di mode normal + Tailscale (dan MCP aktif).
    /// Mengembalikan keadaan untuk UI, atau `None` kalau tidak ada yang berjalan.
    pub fn tick(&mut self, root: &Path, config: &remote::RemoteAccess, wanted: bool) -> Option<TunnelState> {
        let (port, generation) = (config.port(), config.tunnel_generation());
        if generation != self.seen_generation {
            // "Nyalakan ulang" dari UI: coba lagi sekarang, jangan menunggu jeda.
            self.seen_generation = generation;
            self.retry_at = None;
        }
        if let Some(job) = self.job.take() {
            return match job.rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.job = Some(job);
                    Some(self.last.clone().unwrap_or_else(|| TunnelState::new(Phase::Starting, None, None)))
                }
                Ok(result) => self.finish(root, job.kind, result),
                Err(TryRecvError::Disconnected) => {
                    self.finish(root, job.kind, Err(Problem::Other("proses tailscale berhenti tiba-tiba".into())))
                }
            };
        }
        if let Some(applied) = &self.applied {
            let stale = !wanted || applied.port != port || applied.generation != generation;
            if stale {
                self.spawn(JobKind::Stop);
                return self.report(TunnelState::new(Phase::Starting, None, None));
            }
            if self.checked.elapsed() >= self.recheck {
                self.checked = Instant::now();
                self.spawn(JobKind::Ensure { port, generation });
            }
            return self.last.clone();
        }
        if !wanted {
            self.last = None;
            self.retry_at = None;
            return None;
        }
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return self.last.clone();
        }
        self.spawn(JobKind::Ensure { port, generation });
        self.report(TunnelState::new(Phase::Starting, None, None))
    }
}

/// Saat daemon berhenti dengan wajar, Funnel yang kita nyalakan ikut dimatikan.
impl Drop for FunnelRunner {
    fn drop(&mut self) {
        if self.applied.is_none() {
            return;
        }
        if let Some(bin) = self.bin_override.clone().or_else(locate) {
            let _ = disable_funnel(&bin);
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn izin_operator_dibaca_dan_nama_akun_divalidasi() {
        assert_eq!(parse_operator(r#"{"OperatorUser":"kudo","Hostname":"x"}"#).as_deref(), Some("kudo"));
        assert_eq!(parse_operator(r#"{"OperatorUser":""}"#), None);
        assert_eq!(parse_operator(r#"{"Hostname":"x"}"#), None);
        assert_eq!(parse_operator("bukan json"), None);
        assert!(valid_user("kudo") && valid_user("evan.al-munawar_1"));
        assert!(!valid_user("") && !valid_user("-rf") && !valid_user("a b") && !valid_user("a;b") && !valid_user(&"x".repeat(33)));
    }
    use super::*;

    const STATUS_OK: &str = r#"{"Version":"1.80.0","BackendState":"Running","AuthURL":"","Self":{"DNSName":"Laptop-Kudo.tail1234.ts.net.","Online":true}}"#;

    #[test]
    fn status_dibaca_dan_alamat_dirapikan() {
        let node = parse_status(STATUS_OK).unwrap();
        assert_eq!(node.backend, "Running");
        assert_eq!(node.dns_name.as_deref(), Some("laptop-kudo.tail1234.ts.net"));
        assert_eq!(node.auth_url, None);

        let login = parse_status(r#"{"BackendState":"NeedsLogin","AuthURL":"https://login.tailscale.com/a/abc123","Self":null}"#).unwrap();
        assert_eq!((login.backend.as_str(), login.dns_name), ("NeedsLogin", None));
        assert_eq!(login.auth_url.as_deref(), Some("https://login.tailscale.com/a/abc123"));
        assert!(parse_status("bukan json").is_err());
    }

    #[test]
    fn tautan_tailscale_diambil_dari_pesan() {
        let text = "Funnel is not enabled on your tailnet.\nTo enable, visit:\n\n\thttps://login.tailscale.com/f/funnel?node=n123abc\n";
        assert_eq!(extract_tailscale_url(text).as_deref(), Some("https://login.tailscale.com/f/funnel?node=n123abc"));
        assert_eq!(extract_tailscale_url("lihat https://contoh.com/tailscale.com dan https://evil-tailscale.com/x"), None);
        assert_eq!(
            extract_tailscale_url("To authenticate, visit: https://login.tailscale.com/a/xyz."),
            Some("https://login.tailscale.com/a/xyz".into())
        );
    }

    #[test]
    fn hanya_tautan_tailscale_yang_boleh_dibuka() {
        for ok in ["https://tailscale.com/download", "https://login.tailscale.com/a/abc"] {
            assert!(is_tailscale_url(ok), "{ok}");
        }
        for bad in [
            "http://tailscale.com/download",
            "https://tailscale.com.evil.com/x",
            "https://evil-tailscale.com/",
            "https://tailscale.com@evil.com/",
            "https://tailscale.com:8443@evil.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "",
        ] {
            assert!(!is_tailscale_url(bad), "{bad}");
        }
    }

    #[test]
    fn masalah_dikenali_dari_pesan_tailscale() {
        assert_eq!(classify("failed to connect to local Tailscale service; is Tailscale running?"), Problem::DaemonDown);
        assert_eq!(classify("Access denied: serve config denied\nUse 'sudo tailscale ...'. To not require root, use 'sudo tailscale set --operator=$USER' once."), Problem::NeedsOperator);
        assert_eq!(
            classify("Funnel is not enabled on your tailnet.\nTo enable, visit:\n https://login.tailscale.com/f/funnel?node=n1"),
            Problem::AdminSetup(Some("https://login.tailscale.com/f/funnel?node=n1".into()))
        );
        assert_eq!(classify("sesuatu\nyang aneh"), Problem::Other("yang aneh".into()));
        for problem in [Problem::NeedsOperator, Problem::Foreign, Problem::AdminSetup(None)] {
            assert!(!problem.message().is_empty());
        }
        assert!(Problem::NeedsOperator.message().contains("sudo tailscale set --operator=$USER"));
    }

    fn funnel_json(proxy: &str, allow: bool) -> String {
        format!(
            r#"{{"TCP":{{"443":{{"HTTPS":true}}}},"Web":{{"laptop.ts.net:443":{{"Handlers":{{"/":{{"Proxy":"{proxy}"}}}}}}}},"AllowFunnel":{{"laptop.ts.net:443":{allow}}}}}"#
        )
    }

    #[test]
    fn konfigurasi_funnel_dibedakan_kosong_milik_kita_dan_milik_lain() {
        assert_eq!(parse_funnel("{}", 7821), Ok(FunnelConfig::Empty));
        assert_eq!(parse_funnel("", 7821), Ok(FunnelConfig::Empty));
        assert_eq!(parse_funnel("No serve config", 7821), Ok(FunnelConfig::Empty));
        assert_eq!(parse_funnel(&funnel_json("http://127.0.0.1:7821", true), 7821), Ok(FunnelConfig::Ours));
        assert_eq!(parse_funnel(&funnel_json("http://localhost:7821", true), 7821), Ok(FunnelConfig::Ours));
        // Sudah mengarah ke kita tapi belum publik: aman dinyalakan.
        assert_eq!(parse_funnel(&funnel_json("http://127.0.0.1:7821", false), 7821), Ok(FunnelConfig::Empty));
        // Port lain atau lebih dari satu handler: milik orang lain, tidak ditimpa.
        assert_eq!(parse_funnel(&funnel_json("http://127.0.0.1:3000", true), 7821), Ok(FunnelConfig::Foreign));
        let two = r#"{"Web":{"h:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:7821"},"/api":{"Proxy":"http://127.0.0.1:9"}}}},"AllowFunnel":{"h:443":true}}"#;
        assert_eq!(parse_funnel(two, 7821), Ok(FunnelConfig::Foreign));
        assert_eq!(parse_funnel(r#"{"TCP":{"443":{"TCPForward":"127.0.0.1:22"}}}"#, 7821), Ok(FunnelConfig::Foreign));
        assert!(parse_funnel("aneh", 7821).is_err());
    }

    #[test]
    fn status_tanpa_tailscale_menunjukkan_belum_terpasang() {
        let status = status_of(None);
        assert_eq!((status.installed, status.state), (false, "not_installed"));
        assert_eq!(status.download_url, "https://tailscale.com/download");
    }
}

#[cfg(all(test, unix))]
mod proses {
    use super::*;

    const STATUS_OK: &str = r#"{"BackendState":"Running","AuthURL":"","Self":{"DNSName":"laptop.tail1234.ts.net."}}"#;

    /// Tailscale palsu: `status` membaca `$0.status`; konfigurasi funnel disimpan di `$0.cfg`.
    const FAKE: &str = r#"S="$0.status"; C="$0.cfg"
case "$1" in
  status) cat "$S"; [ -f "$0.statusfail" ] && exit 1; exit 0 ;;
  version) echo "1.80.0" ;;
  up) cat "$0.up"; exit "$(cat "$0.upcode" 2>/dev/null || echo 0)" ;;
  funnel)
    case "$2" in
      status) if [ -f "$C" ]; then cat "$C"; else echo "{}"; fi ;;
      --bg)
        [ -f "$0.deny" ] && { cat "$0.deny" >&2; exit 1; }
        echo "$@" >> "$0.calls"
        printf '{"TCP":{"443":{"HTTPS":true}},"Web":{"laptop.tail1234.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:%s"}}}},"AllowFunnel":{"laptop.tail1234.ts.net:443":true}}' "$3" > "$C" ;;
      --https=443) echo "$@" >> "$0.offs"; rm -f "$C" ;;
    esac ;;
esac"#;

    fn fake(root: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = root.join("fakebin");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tailscale");
        std::fs::write(&path, format!("#!/bin/sh\n{FAKE}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(format!("{}.status", path.display()), STATUS_OK).unwrap();
        path
    }

    fn side(bin: &Path, ext: &str) -> PathBuf {
        PathBuf::from(format!("{}.{ext}", bin.display()))
    }

    fn setup(root: &Path) {
        remote::update(root, |a| {
            a.set_enabled(true);
            a.ensure_token();
            a.set_mode(remote::Mode::Normal);
            a.set_provider(remote::Provider::Tailscale);
            a.set_named_tunnel(true);
            Ok(())
        })
        .unwrap();
    }

    fn tick_until(runner: &mut FunnelRunner, root: &Path, wanted: bool, what: &str, done: impl Fn(&Option<TunnelState>) -> bool) -> Option<TunnelState> {
        for _ in 0..200 {
            let config = remote::load(root).unwrap();
            let state = runner.tick(root, &config, wanted);
            if done(&state) {
                return state;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("tidak tercapai: {what}");
    }

    #[test]
    fn menyalakan_funnel_menulis_alamat_dan_mematikannya_menghapus_alamat() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = fake(tmp.path());
        setup(tmp.path());
        let mut runner = FunnelRunner::for_test(bin.clone(), Duration::from_millis(100), Duration::from_secs(60));

        let state = tick_until(&mut runner, tmp.path(), true, "berjalan", |s| s.as_ref().is_some_and(|s| s.phase == Phase::Running)).unwrap();
        assert_eq!(state.host.as_deref(), Some("laptop.tail1234.ts.net"));
        assert_eq!(remote::load(tmp.path()).unwrap().public_host(), Some("laptop.tail1234.ts.net"));
        assert_eq!(std::fs::read_to_string(side(&bin, "calls")).unwrap().trim(), "funnel --bg 7821");
        assert!(runner.engaged());

        tick_until(&mut runner, tmp.path(), false, "mati", |s| s.is_none());
        assert!(!runner.engaged());
        assert_eq!(remote::load(tmp.path()).unwrap().public_host(), None);
        assert_eq!(std::fs::read_to_string(side(&bin, "offs")).unwrap().trim(), "funnel --https=443 off");
    }

    #[test]
    fn konfigurasi_milik_kita_dipakai_ulang_dan_milik_orang_lain_tidak_ditimpa() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = fake(tmp.path());
        setup(tmp.path());

        // Sudah menyala dari sesi sebelumnya: tidak dinyalakan dua kali.
        std::fs::write(side(&bin, "cfg"), r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"x:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:7821"}}}},"AllowFunnel":{"x:443":true}}"#).unwrap();
        let mut runner = FunnelRunner::for_test(bin.clone(), Duration::from_millis(100), Duration::from_secs(60));
        tick_until(&mut runner, tmp.path(), true, "berjalan", |s| s.as_ref().is_some_and(|s| s.phase == Phase::Running));
        assert!(!side(&bin, "calls").exists());

        // Milik orang lain di port 443: gagal jelas, tidak ditimpa.
        let other = tempfile::tempdir().unwrap();
        let bin2 = fake(other.path());
        setup(other.path());
        let foreign = r#"{"Web":{"x:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:3000"}}}},"AllowFunnel":{"x:443":true}}"#;
        std::fs::write(side(&bin2, "cfg"), foreign).unwrap();
        let mut runner2 = FunnelRunner::for_test(bin2.clone(), Duration::from_secs(30), Duration::from_secs(60));
        let state = tick_until(&mut runner2, other.path(), true, "gagal", |s| s.as_ref().is_some_and(|s| s.phase == Phase::Failed)).unwrap();
        assert!(state.message.unwrap().contains("tailscale funnel reset"));
        assert!(!side(&bin2, "calls").exists(), "tidak boleh menimpa");
        assert_eq!(std::fs::read_to_string(side(&bin2, "cfg")).unwrap(), foreign);
        assert_eq!(remote::load(other.path()).unwrap().public_host(), None);
    }

    #[test]
    fn masalah_umum_dijelaskan_ke_user() {
        let cases: [(&str, &str, &str); 3] = [
            ("belum login", r#"{"BackendState":"NeedsLogin","AuthURL":"https://login.tailscale.com/a/x"}"#, "belum login"),
            ("diputus", r#"{"BackendState":"Stopped","Self":{"DNSName":"a.ts.net."}}"#, "diputus"),
            ("funnel belum diizinkan", STATUS_OK, "https://login.tailscale.com/f/funnel?node=n1"),
        ];
        for (name, status, expect) in cases {
            let tmp = tempfile::tempdir().unwrap();
            let bin = fake(tmp.path());
            setup(tmp.path());
            std::fs::write(side(&bin, "status"), status).unwrap();
            if name == "funnel belum diizinkan" {
                std::fs::write(side(&bin, "deny"), "Funnel is not enabled on your tailnet.\nTo enable, visit:\n https://login.tailscale.com/f/funnel?node=n1\n").unwrap();
            }
            let mut runner = FunnelRunner::for_test(bin, Duration::from_secs(30), Duration::from_secs(60));
            let state = tick_until(&mut runner, tmp.path(), true, name, |s| s.as_ref().is_some_and(|s| s.phase == Phase::Failed)).unwrap();
            assert!(state.message.as_deref().unwrap().contains(expect), "{name}: {:?}", state.message);
        }
    }

    #[test]
    fn tailscale_tidak_ada_gagal_jelas_dan_nyalakan_ulang_mencoba_lagi_tanpa_menunggu() {
        let tmp = tempfile::tempdir().unwrap();
        setup(tmp.path());
        let mut runner = FunnelRunner::for_test(tmp.path().join("tidak-ada"), Duration::from_secs(300), Duration::from_secs(60));
        let state = tick_until(&mut runner, tmp.path(), true, "gagal", |s| s.as_ref().is_some_and(|s| s.phase == Phase::Failed)).unwrap();
        assert!(state.message.unwrap().contains("belum terpasang"));

        // Jeda 300 detik, tapi "Nyalakan ulang" (generation naik) mencoba lagi sekarang.
        let bin = fake(tmp.path());
        runner.bin_override = Some(bin);
        remote::update(tmp.path(), |a| {
            a.restart_tunnel();
            Ok(())
        })
        .unwrap();
        tick_until(&mut runner, tmp.path(), true, "berjalan", |s| s.as_ref().is_some_and(|s| s.phase == Phase::Running));
    }

    #[test]
    fn nyalakan_ulang_dan_ganti_port_memakai_konfigurasi_baru() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = fake(tmp.path());
        setup(tmp.path());
        let mut runner = FunnelRunner::for_test(bin.clone(), Duration::from_millis(100), Duration::from_secs(60));
        tick_until(&mut runner, tmp.path(), true, "berjalan", |s| s.as_ref().is_some_and(|s| s.phase == Phase::Running));

        remote::update(tmp.path(), |a| a.set_port(7900)).unwrap();
        for _ in 0..400 {
            let config = remote::load(tmp.path()).unwrap();
            runner.tick(tmp.path(), &config, true);
            let calls = std::fs::read_to_string(side(&bin, "calls")).unwrap_or_default();
            if calls.contains("funnel --bg 7900") {
                assert!(std::fs::read_to_string(side(&bin, "offs")).unwrap().contains("off"));
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("funnel tidak dipindah ke port baru");
    }

    #[test]
    fn login_mengembalikan_tautan_atau_selesai_dan_operator_dijelaskan() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = fake(tmp.path());
        std::fs::write(side(&bin, "up"), "\nTo authenticate, visit:\n\n\thttps://login.tailscale.com/a/abc123\n").unwrap();
        std::fs::write(side(&bin, "upcode"), "1").unwrap();
        match login(&bin) {
            Ok(LoginOutcome::Url(url)) => assert_eq!(url, "https://login.tailscale.com/a/abc123"),
            _ => panic!("harus mengembalikan tautan"),
        }

        std::fs::write(side(&bin, "upcode"), "0").unwrap();
        assert!(matches!(login(&bin), Ok(LoginOutcome::Done)));

        std::fs::write(side(&bin, "up"), "Access denied: prefs write access denied\nUse 'sudo tailscale up'.").unwrap();
        std::fs::write(side(&bin, "upcode"), "1").unwrap();
        std::fs::write(side(&bin, "status"), r#"{"BackendState":"NeedsLogin"}"#).unwrap();
        assert_eq!(login(&bin).err(), Some(Problem::NeedsOperator));
    }

    #[test]
    fn perintah_yang_menggantung_dihentikan_sesuai_batas_waktu() {
        let tmp = tempfile::tempdir().unwrap();
        use std::os::unix::fs::PermissionsExt;
        let path = tmp.path().join("lambat");
        std::fs::write(&path, "#!/bin/sh\necho mulai\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = Instant::now();
        let out = run_cli(&path, &[], Duration::from_millis(300)).unwrap();
        assert!(out.timed_out && !out.ok && out.text.contains("mulai"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn runner_utama_menyerahkan_mode_tailscale_ke_funnel_dan_membersihkan_saat_pindah_mode() {
        use crate::tunnel::{read_state, Runner};
        let tmp = tempfile::tempdir().unwrap();
        let bin = fake(tmp.path());
        setup(tmp.path());
        let funnel = FunnelRunner::for_test(bin.clone(), Duration::from_millis(100), Duration::from_secs(60));
        let mut runner = Runner::new(tmp.path()).with_funnel(funnel);

        for _ in 0..200 {
            runner.tick();
            if read_state(tmp.path()).phase == Phase::Running {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let state = read_state(tmp.path());
        assert_eq!((state.phase, state.host.as_deref()), (Phase::Running, Some("laptop.tail1234.ts.net")));

        // Pindah ke mode try: Funnel dimatikan dan alamat Tailscale dibersihkan.
        remote::update(tmp.path(), |a| {
            a.set_mode(remote::Mode::Try);
            Ok(())
        })
        .unwrap();
        for _ in 0..200 {
            runner.tick();
            if remote::load(tmp.path()).unwrap().public_host().is_none() && !side(&bin, "cfg").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(remote::load(tmp.path()).unwrap().public_host(), None);
        assert!(!side(&bin, "cfg").exists(), "konfigurasi Funnel harus dihapus");
    }
}
