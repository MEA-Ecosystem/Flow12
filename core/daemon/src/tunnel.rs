//! Menjalankan tunnel cloudflared untuk MCP jarak jauh atas permintaan user,
//! dan mengawasinya dari loop daemon. Ada dua macam:
//!
//! - **Quick tunnel** (mode `try`, niat `tunnel`): tanpa akun, alamatnya
//!   `trycloudflare.com` dibaca dari keluaran dan ditulis ke `public_host`.
//! - **Tunnel bernama** (mode `normal` + Cloudflare, niat `named_tunnel`):
//!   memakai token dari dashboard Cloudflare lewat variabel lingkungan
//!   `TUNNEL_TOKEN` (bukan argumen, supaya tidak terlihat di daftar proses).
//!   Alamatnya milik user (`public_host`) dan tidak pernah diubah atau
//!   dihapus oleh daemon.
//!
//! UI hanya menulis niatnya ke `remote-access.json` (dan
//! `tunnel_generation` untuk minta mulai ulang). Tiap putaran daemon
//! memanggil [`Runner::tick`], yang menyamakan proses `cloudflared` dengan
//! niat itu: menyalakan, mematikan, memulai ulang, dan mencoba lagi dengan
//! jeda kalau gagal. Alamat `trycloudflare.com` yang dibaca dari keluaran
//! program ditulis ke `public_host` supaya URL konektor muncul sendiri, dan
//! dihapus lagi saat tunnel berhenti. Keadaan terkini untuk UI ada di
//! `tunnel-state.json`.
//!
//! Tunnel ikut mati bersama daemon yang berhenti dengan wajar. Kalau daemon
//! dimatikan paksa, proses `cloudflared` bisa tertinggal sampai dihentikan
//! manual; token tetap dibutuhkan untuk memakai alamatnya.

use crate::tailscale::FunnelRunner;
use crate::{cloudflared, remote};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const STATE_FILE: &str = "tunnel-state.json";
const RETRY_DELAY: Duration = Duration::from_secs(15);
const URL_TIMEOUT: Duration = Duration::from_secs(60);
const TAIL_LINES: usize = 12;
const QUICK_TUNNEL_DOMAIN: &str = ".trycloudflare.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Stopped,
    Starting,
    Running,
    Failed,
}

/// Keadaan tunnel untuk UI. Bawaannya `Stopped` tanpa alamat.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TunnelState {
    #[serde(default)]
    pub phase: Phase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl TunnelState {
    pub(crate) fn new(phase: Phase, host: Option<String>, message: Option<String>) -> Self {
        Self { phase, host, message }
    }
}

pub fn read_state(root: &Path) -> TunnelState {
    std::fs::read_to_string(root.join(STATE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_state(root: &Path, state: &TunnelState) {
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(root)?;
        let temp = root.join(format!("{STATE_FILE}.tmp"));
        std::fs::write(&temp, serde_json::to_vec_pretty(state)?)?;
        std::fs::rename(&temp, root.join(STATE_FILE))
    })();
    if let Err(e) = result {
        tracing::warn!("gagal menulis {STATE_FILE}: {e}");
    }
}

/// Alamat quick tunnel dari satu baris keluaran cloudflared, misalnya
/// `|  https://calm-fox-123.trycloudflare.com  |` menjadi `calm-fox-123.trycloudflare.com`.
/// `api.trycloudflare.com` (alamat layanan Cloudflare yang muncul di pesan
/// galat) dan nama bertingkat tidak dihitung.
pub fn parse_quick_tunnel_host(line: &str) -> Option<String> {
    line.match_indices("https://").find_map(|(at, _)| {
        let host: String = line[at + "https://".len()..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
            .collect::<String>()
            .to_ascii_lowercase();
        let label = host.strip_suffix(QUICK_TUNNEL_DOMAIN)?;
        let valid = !label.is_empty()
            && label != "api"
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        valid.then_some(host)
    })
}

/// Keluaran proses yang dibaca thread pembaca: alamat (kalau sudah muncul)
/// dan beberapa baris terakhir untuk pesan galat.
#[derive(Default)]
struct Shared {
    host: Option<String>,
    /// Tunnel bernama sudah terdaftar di Cloudflare (`Registered tunnel connection`).
    connected: bool,
    tail: VecDeque<String>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// `secret` (token tunnel) disensor dari tiap baris sebelum disimpan, jadi tidak
/// bisa sampai ke pesan galat, `tunnel-state.json`, atau UI.
fn pump(reader: impl Read, shared: Arc<Mutex<Shared>>, secret: Option<String>) {
    for chunk in BufReader::new(reader).split(b'\n') {
        let Ok(bytes) = chunk else { break };
        let mut line = String::from_utf8_lossy(&bytes).trim().to_string();
        if let Some(secret) = secret.as_deref().filter(|s| !s.is_empty()) {
            line = line.replace(secret, "<token>");
        }
        if line.is_empty() {
            continue;
        }
        let mut shared = lock(&shared);
        if shared.host.is_none() {
            shared.host = parse_quick_tunnel_host(&line);
        }
        if line.contains("Registered tunnel connection") {
            shared.connected = true;
        }
        if shared.tail.len() == TAIL_LINES {
            shared.tail.pop_front();
        }
        shared.tail.push_back(line.chars().take(300).collect());
    }
}

/// Baris yang paling berguna untuk menjelaskan kegagalan: yang bertanda ERR, kalau tidak ada yang terakhir.
fn useful_line(shared: &Mutex<Shared>) -> Option<String> {
    let shared = lock(shared);
    shared
        .tail
        .iter()
        .rev()
        .find(|line| line.contains("ERR"))
        .or(shared.tail.back())
        .cloned()
}

fn exit_message(status: ExitStatus, shared: &Mutex<Shared>) -> String {
    let code = status.code().map_or_else(|| "dihentikan".to_string(), |c| format!("kode {c}"));
    match useful_line(shared) {
        Some(line) => format!("cloudflared berhenti ({code}): {line}"),
        None => format!("cloudflared berhenti ({code})"),
    }
}

/// Apa yang harus berjalan. Dibandingkan tiap putaran untuk tahu kapan proses perlu diganti.
#[derive(Clone, PartialEq, Eq)]
enum Plan {
    Quick { port: u16 },
    /// Port tidak berpengaruh: tujuan tunnel bernama diatur di dashboard Cloudflare.
    Named { token: String },
}

const NAMED_INCOMPLETE: &str = "isi token tunnel dan host publik dulu, baru tunnel bisa dinyalakan";

struct Active {
    child: Child,
    plan: Plan,
    generation: u64,
    started: Instant,
    shared: Arc<Mutex<Shared>>,
    /// Alamat yang sudah ditulis ke `public_host`.
    applied: Option<String>,
}

/// Menyamakan proses cloudflared dengan `remote-access.json`; dipanggil berkala oleh daemon.
pub struct Runner {
    root: PathBuf,
    active: Option<Active>,
    retry_at: Option<Instant>,
    state: TunnelState,
    retry_delay: Duration,
    url_timeout: Duration,
    /// Mode normal + Tailscale: Funnel bukan proses anak, jadi punya penyama sendiri.
    funnel: FunnelRunner,
}

impl Runner {
    /// Sisa keadaan dari daemon sebelumnya yang mati tanpa membersihkan
    /// (alamat lama di `public_host`) dihapus di sini.
    pub fn new(root: &Path) -> Self {
        let leftover = read_state(root);
        let mut runner = Self {
            root: root.to_path_buf(),
            active: None,
            retry_at: None,
            state: leftover.clone(),
            retry_delay: RETRY_DELAY,
            url_timeout: URL_TIMEOUT,
            funnel: FunnelRunner::default(),
        };
        if leftover != TunnelState::default() {
            // Hanya alamat quick tunnel yang milik daemon; host tunnel bernama milik user.
            if let Some(host) = leftover.host.as_ref().filter(|h| h.ends_with(QUICK_TUNNEL_DOMAIN)) {
                runner.clear_host(host);
            }
            runner.set_state(TunnelState::default());
        }
        runner
    }

    #[cfg(test)]
    pub(crate) fn with_funnel(mut self, funnel: FunnelRunner) -> Self {
        self.funnel = funnel;
        self
    }

    #[cfg(test)]
    fn with_timing(mut self, retry_delay: Duration, url_timeout: Duration) -> Self {
        self.retry_delay = retry_delay;
        self.url_timeout = url_timeout;
        self
    }

    pub fn tick(&mut self) {
        let config = match remote::load(&self.root) {
            Ok(config) => config,
            Err(_) => {
                self.stop_active();
                self.retry_at = None;
                self.set_state(TunnelState::default());
                return;
            }
        };
        // Sama seperti server MCP: tanpa token atau saat MCP mati, tidak ada tunnel.
        let base = config.enabled() && config.token().is_some();

        // Tailscale Funnel hidup di tailscaled, bukan di proses anak. Selama Funnel
        // dinyalakan atau masih perlu dimatikan, hanya penyamanya yang bekerja.
        let funnel_wanted = base
            && config.mode() == remote::Mode::Normal
            && config.provider() == remote::Provider::Tailscale
            && config.named_tunnel();
        if funnel_wanted || self.funnel.engaged() {
            if self.active.is_some() {
                self.stop_active();
                self.retry_at = None;
            }
            let state = self.funnel.tick(&self.root, &config, funnel_wanted).unwrap_or_default();
            self.set_state(state);
            return;
        }

        let mut incomplete = false;
        let plan = if base && config.mode() == remote::Mode::Try && config.tunnel() {
            Some(Plan::Quick { port: config.port() })
        } else if base
            && config.mode() == remote::Mode::Normal
            && config.provider() == remote::Provider::Cloudflare
            && config.named_tunnel()
        {
            match (config.tunnel_token(), config.public_host()) {
                (Some(token), Some(_)) => Some(Plan::Named { token: token.to_string() }),
                _ => {
                    incomplete = true;
                    None
                }
            }
        } else {
            None
        };
        let generation = config.tunnel_generation();

        let outdated = self
            .active
            .as_ref()
            .is_some_and(|a| Some(&a.plan) != plan.as_ref() || a.generation != generation);
        if self.active.is_some() && (plan.is_none() || outdated) {
            self.stop_active();
            self.retry_at = None;
        }
        if self.active.is_some() {
            self.watch(config.public_host().map(str::to_string));
            return;
        }
        let Some(plan) = plan else {
            self.retry_at = None;
            self.set_state(if incomplete {
                TunnelState::new(Phase::Failed, None, Some(NAMED_INCOMPLETE.into()))
            } else {
                TunnelState::default()
            });
            return;
        };
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        self.start(plan, generation);
    }

    fn start(&mut self, plan: Plan, generation: u64) {
        let Some(found) = cloudflared::locate(&self.root) else {
            return self.fail("cloudflared belum terpasang, pasang dulu dari Pengaturan".into());
        };
        let mut command = Command::new(&found.path);
        let secret = match &plan {
            Plan::Quick { port } => {
                command.args(["tunnel", "--no-autoupdate", "--url", &format!("http://127.0.0.1:{port}")]);
                None
            }
            Plan::Named { token } => {
                command.args(["tunnel", "--no-autoupdate", "run"]).env("TUNNEL_TOKEN", token);
                Some(token.clone())
            }
        };
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        cloudflared::hide_window(&mut command);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => return self.fail(format!("gagal menjalankan cloudflared: {e}")),
        };
        let shared = Arc::new(Mutex::new(Shared::default()));
        if let Some(out) = child.stdout.take() {
            let (shared, secret) = (shared.clone(), secret.clone());
            std::thread::spawn(move || pump(out, shared, secret));
        }
        if let Some(err) = child.stderr.take() {
            let (shared, secret) = (shared.clone(), secret.clone());
            std::thread::spawn(move || pump(err, shared, secret));
        }
        match &plan {
            Plan::Quick { port } => tracing::info!("tunnel cloudflared dijalankan untuk port {port}"),
            Plan::Named { .. } => tracing::info!("tunnel bernama cloudflared dijalankan"),
        }
        self.active = Some(Active { child, plan, generation, started: Instant::now(), shared, applied: None });
        self.set_state(TunnelState::new(Phase::Starting, None, None));
    }

    /// Memeriksa proses yang sedang berjalan: berhenti sendiri, belum siap, atau sehat.
    /// `named_host` adalah host publik milik user (dipakai tunnel bernama).
    fn watch(&mut self, named_host: Option<String>) {
        enum Outcome {
            Alive { ready_named: bool },
            Exited(String),
            NotReady { named: bool },
        }
        let outcome = {
            let Some(active) = self.active.as_mut() else { return };
            let named = matches!(active.plan, Plan::Named { .. });
            match active.child.try_wait() {
                Ok(Some(status)) => Outcome::Exited(exit_message(status, &active.shared)),
                Err(e) => Outcome::Exited(format!("gagal memeriksa cloudflared: {e}")),
                Ok(None) => {
                    let ready = {
                        let shared = lock(&active.shared);
                        if named { shared.connected } else { shared.host.is_some() }
                    };
                    if !ready && active.started.elapsed() > self.url_timeout {
                        Outcome::NotReady { named }
                    } else {
                        Outcome::Alive { ready_named: named && ready }
                    }
                }
            }
        };
        match outcome {
            Outcome::Alive { ready_named: true } => {
                self.set_state(TunnelState::new(Phase::Running, named_host, None));
            }
            Outcome::Alive { ready_named: false } => self.apply_host(),
            Outcome::Exited(message) => self.fail(message),
            Outcome::NotReady { named } => {
                let detail = self.active.as_ref().and_then(|a| useful_line(&a.shared));
                let what = if named { "belum tersambung ke Cloudflare" } else { "belum mendapat alamat dari Cloudflare" };
                let mut message = format!("{what} dalam {} detik", self.url_timeout.as_secs());
                if let Some(line) = detail {
                    message = format!("{message}: {line}");
                }
                self.fail(message);
            }
        }
    }

    /// Menulis alamat yang baru terbaca ke `public_host` (sekali per proses).
    fn apply_host(&mut self) {
        let Some(active) = self.active.as_ref() else { return };
        if active.applied.is_some() {
            return;
        }
        let Some(host) = lock(&active.shared).host.clone() else { return };
        match remote::update(&self.root, |access| access.set_public_host(Some(&host))) {
            Ok(()) => {
                if let Some(active) = self.active.as_mut() {
                    active.applied = Some(host.clone());
                }
                tracing::info!("tunnel cloudflared aktif di {host}");
                self.set_state(TunnelState::new(Phase::Running, Some(host), None));
            }
            Err(e) => self.set_state(TunnelState::new(
                Phase::Starting,
                None,
                Some(format!("alamat tunnel belum bisa disimpan: {e}")),
            )),
        }
    }

    /// Menghentikan proses (kalau ada) dan menghapus alamatnya dari pengaturan.
    fn stop_active(&mut self) {
        let Some(mut active) = self.active.take() else { return };
        let _ = active.child.kill();
        let _ = active.child.wait();
        if let Some(host) = active.applied.take() {
            self.clear_host(&host);
        }
        tracing::info!("tunnel cloudflared dihentikan");
    }

    fn fail(&mut self, message: String) {
        self.stop_active();
        tracing::warn!("{message}");
        self.retry_at = Some(Instant::now() + self.retry_delay);
        self.set_state(TunnelState::new(Phase::Failed, None, Some(message)));
    }

    /// Hanya alamat milik tunnel ini yang dihapus; host yang diisi user sendiri tidak disentuh.
    fn clear_host(&self, host: &str) {
        let _ = remote::update(&self.root, |access| {
            if access.public_host() == Some(host) {
                access.set_public_host(None)?;
            }
            Ok(())
        });
    }

    fn set_state(&mut self, state: TunnelState) {
        if state != self.state {
            write_state(&self.root, &state);
            self.state = state;
        }
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.stop_active();
        self.set_state(TunnelState::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alamat_dibaca_dari_keluaran_cloudflared() {
        let box_line = "2026-12-17T10:00:01Z INF |  https://calm-fox-123.trycloudflare.com                                    |";
        assert_eq!(parse_quick_tunnel_host(box_line).as_deref(), Some("calm-fox-123.trycloudflare.com"));
        assert_eq!(
            parse_quick_tunnel_host("Visit it at (it may take some time to be reachable): https://A-B.TryCloudflare.com").as_deref(),
            Some("a-b.trycloudflare.com")
        );
        // Alamat layanan Cloudflare di pesan galat, domain lain, dan nama aneh tidak dihitung.
        for line in [
            "ERR failed to request quick Tunnel: Post \"https://api.trycloudflare.com/tunnel\": dial tcp: no such host",
            "https://evil.example.com/x.trycloudflare.com",
            "https://trycloudflare.com",
            "https://a.b.trycloudflare.com",
            "https://-bad-.trycloudflare.com",
            "http://calm-fox.trycloudflare.com",
            "Requesting new quick Tunnel on trycloudflare.com...",
            "",
        ] {
            assert_eq!(parse_quick_tunnel_host(line), None, "{line}");
        }
        // Setelah alamat palsu, alamat sungguhan di baris yang sama tetap ditemukan.
        assert_eq!(
            parse_quick_tunnel_host("https://api.trycloudflare.com lalu https://ok-1.trycloudflare.com").as_deref(),
            Some("ok-1.trycloudflare.com")
        );
    }

    #[test]
    fn keadaan_tersimpan_dan_file_hilang_atau_rusak_dianggap_mati() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(read_state(tmp.path()), TunnelState::default());
        let state = TunnelState::new(Phase::Running, Some("a.trycloudflare.com".into()), None);
        write_state(tmp.path(), &state);
        assert_eq!(read_state(tmp.path()), state);
        let json = std::fs::read_to_string(tmp.path().join(STATE_FILE)).unwrap();
        assert!(json.contains("\"running\"") && !json.contains("message"), "{json}");
        std::fs::write(tmp.path().join(STATE_FILE), "{ rusak").unwrap();
        assert_eq!(read_state(tmp.path()), TunnelState::default());
    }

    #[cfg(unix)]
    mod proses {
        use super::*;
        use std::time::Duration;

        const WORKS: &str = r#"echo "$@" > "$0.args"
echo $$ > "$0.pid"
echo "x INF Requesting new quick Tunnel on trycloudflare.com..." >&2
echo "x INF |  https://calm-fox-$$.trycloudflare.com  |" >&2
exec sleep 60"#;

        fn fake_cloudflared(root: &Path, body: &str) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;
            let path = cloudflared::managed_path(root);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        /// Mengubah pengaturan yang tidak mungkin gagal (tanpa nilai kembalian).
        fn change(root: &Path, edit: impl FnOnce(&mut remote::RemoteAccess)) {
            remote::update(root, |a| {
                edit(a);
                Ok(())
            })
            .unwrap();
        }

        fn configure(root: &Path, change: impl FnOnce(&mut remote::RemoteAccess)) {
            remote::update(root, |a| {
                a.set_enabled(true);
                a.ensure_token();
                a.set_tunnel(true);
                change(a);
                Ok(())
            })
            .unwrap();
        }

        fn tick_until(runner: &mut Runner, root: &Path, what: &str, done: impl Fn(&TunnelState) -> bool) -> TunnelState {
            for _ in 0..300 {
                runner.tick();
                let state = read_state(root);
                if done(&state) {
                    return state;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("tidak tercapai: {what}; keadaan terakhir {:?}", read_state(root));
        }

        fn alive(pid: &str) -> bool {
            Command::new("kill")
                .args(["-0", pid])
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        }

        fn pid_of(script: &Path) -> String {
            std::fs::read_to_string(format!("{}.pid", script.display())).unwrap().trim().to_string()
        }

        #[test]
        fn tunnel_menyala_alamat_masuk_pengaturan_dan_bersih_saat_dimatikan() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), WORKS);
            configure(tmp.path(), |_| {});
            let mut runner = Runner::new(tmp.path());

            let state = tick_until(&mut runner, tmp.path(), "berjalan", |s| s.phase == Phase::Running);
            let host = state.host.clone().unwrap();
            assert!(host.starts_with("calm-fox-") && host.ends_with(".trycloudflare.com"), "{host}");
            let config = remote::load(tmp.path()).unwrap();
            assert_eq!(config.public_host(), Some(host.as_str()));
            assert_eq!(config.connector_url(), Some(format!("https://{host}/mcp")));
            let args = std::fs::read_to_string(format!("{}.args", script.display())).unwrap();
            assert_eq!(args.trim(), "tunnel --no-autoupdate --url http://127.0.0.1:7821");
            let pid = pid_of(&script);
            assert!(alive(&pid));

            // User mematikan tunnel: proses berhenti, alamat dan keadaan dibersihkan.
            change(tmp.path(), |a| a.set_tunnel(false));
            runner.tick();
            assert_eq!(read_state(tmp.path()), TunnelState::default());
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), None);
            assert!(!alive(&pid), "proses harus mati");
        }

        #[test]
        fn pindah_ke_mode_normal_menghentikan_quick_tunnel_dan_menghapus_alamatnya() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), WORKS);
            configure(tmp.path(), |_| {});
            let mut runner = Runner::new(tmp.path());
            tick_until(&mut runner, tmp.path(), "berjalan", |s| s.phase == Phase::Running);
            let pid = pid_of(&script);

            change(tmp.path(), |a| a.set_mode(remote::Mode::Normal));
            runner.tick();
            assert_eq!(read_state(tmp.path()), TunnelState::default());
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), None);
            assert!(!alive(&pid), "quick tunnel harus mati");
            assert!(remote::load(tmp.path()).unwrap().tunnel(), "niat user tidak diubah");

            // Kembali ke try: tunnel menyala lagi dengan alamat baru.
            change(tmp.path(), |a| a.set_mode(remote::Mode::Try));
            tick_until(&mut runner, tmp.path(), "menyala lagi", |s| s.phase == Phase::Running);
        }

        const NAMED_OK: &str = r#"echo "$@" > "$0.args"
echo "$TUNNEL_TOKEN" > "$0.token"
echo $$ > "$0.pid"
echo "x INF Registered tunnel connection connIndex=0 location=sin01" >&2
exec sleep 60"#;
        const NAMED_TOKEN: &str = "eyJhIjoiYWJjZGVmMDEyMzQ1Njc4OSIsInQiOiIxMjM0IiwicyI6IndpbGwifQ==";

        fn configure_named(root: &Path, token: Option<&str>, host: Option<&str>) {
            remote::update(root, |a| {
                a.set_enabled(true);
                a.ensure_token();
                a.set_mode(remote::Mode::Normal);
                a.set_tunnel_token(token)?;
                a.set_public_host(host)?;
                a.set_named_tunnel(true);
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn tunnel_bernama_memakai_token_lewat_lingkungan_dan_tidak_menyentuh_host_user() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), NAMED_OK);
            configure_named(tmp.path(), Some(NAMED_TOKEN), Some("mcp.contoh.com"));
            let mut runner = Runner::new(tmp.path());

            let state = tick_until(&mut runner, tmp.path(), "berjalan", |s| s.phase == Phase::Running);
            assert_eq!(state.host.as_deref(), Some("mcp.contoh.com"));
            let args = std::fs::read_to_string(format!("{}.args", script.display())).unwrap();
            assert_eq!(args.trim(), "tunnel --no-autoupdate run", "token tidak boleh ada di argumen");
            let token = std::fs::read_to_string(format!("{}.token", script.display())).unwrap();
            assert_eq!(token.trim(), NAMED_TOKEN);
            assert!(!std::fs::read_to_string(tmp.path().join("tunnel-state.json")).unwrap().contains(NAMED_TOKEN));
            let pid = pid_of(&script);
            assert!(alive(&pid));

            change(tmp.path(), |a| a.set_named_tunnel(false));
            runner.tick();
            assert_eq!(read_state(tmp.path()), TunnelState::default());
            assert!(!alive(&pid), "proses harus mati");
            assert_eq!(
                remote::load(tmp.path()).unwrap().public_host(),
                Some("mcp.contoh.com"),
                "host milik user tidak boleh terhapus"
            );
        }

        #[test]
        fn tunnel_bernama_tanpa_token_atau_host_gagal_jelas_dan_tidak_menjalankan_apa_apa() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), NAMED_OK);
            configure_named(tmp.path(), None, Some("mcp.contoh.com"));
            let mut runner = Runner::new(tmp.path());
            runner.tick();
            let state = read_state(tmp.path());
            assert_eq!(state.phase, Phase::Failed);
            assert!(state.message.unwrap().contains("isi token tunnel"));
            assert!(!Path::new(&format!("{}.pid", script.display())).exists(), "tidak boleh dijalankan");

            // Setelah dilengkapi, tunnel menyala sendiri tanpa menunggu jeda coba ulang.
            change(tmp.path(), |a| a.set_tunnel_token(Some(NAMED_TOKEN)).unwrap());
            tick_until(&mut runner, tmp.path(), "berjalan", |s| s.phase == Phase::Running);
        }

        #[test]
        fn ganti_token_atau_mulai_ulang_memakai_proses_baru() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), NAMED_OK);
            configure_named(tmp.path(), Some(NAMED_TOKEN), Some("mcp.contoh.com"));
            let mut runner = Runner::new(tmp.path());
            tick_until(&mut runner, tmp.path(), "berjalan", |s| s.phase == Phase::Running);
            let first = pid_of(&script);

            change(tmp.path(), |a| a.restart_tunnel());
            runner.tick();
            tick_until(&mut runner, tmp.path(), "berjalan lagi", |s| s.phase == Phase::Running);
            assert_ne!(pid_of(&script), first);
            assert!(!alive(&first));

            let other = format!("{NAMED_TOKEN}AAAA");
            change(tmp.path(), |a| a.set_tunnel_token(Some(&other)).unwrap());
            tick_until(&mut runner, tmp.path(), "token baru", |_| {
                std::fs::read_to_string(format!("{}.token", script.display())).is_ok_and(|t| t.trim() == other)
            });
        }

        #[test]
        fn token_disensor_dari_pesan_gagal() {
            let tmp = tempfile::tempdir().unwrap();
            fake_cloudflared(tmp.path(), "echo \"2026 ERR token $TUNNEL_TOKEN ditolak\" >&2\nexit 1");
            configure_named(tmp.path(), Some(NAMED_TOKEN), Some("mcp.contoh.com"));
            let mut runner = Runner::new(tmp.path());
            let state = tick_until(&mut runner, tmp.path(), "gagal", |s| s.phase == Phase::Failed);
            let message = state.message.unwrap();
            assert!(message.contains("<token> ditolak"), "{message}");
            assert!(!message.contains(NAMED_TOKEN));
        }

        #[test]
        fn tidak_tersambung_dalam_batas_waktu_dianggap_gagal() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), "echo $$ > \"$0.pid\"\necho 'INF menyambung' >&2\nexec sleep 60");
            configure_named(tmp.path(), Some(NAMED_TOKEN), Some("mcp.contoh.com"));
            let mut runner = Runner::new(tmp.path()).with_timing(Duration::from_secs(30), Duration::from_millis(300));
            let state = tick_until(&mut runner, tmp.path(), "gagal", |s| s.phase == Phase::Failed);
            assert!(state.message.unwrap().contains("belum tersambung ke Cloudflare"));
            assert!(!alive(&pid_of(&script)));
        }

        #[test]
        fn sisa_keadaan_tunnel_bernama_tidak_menghapus_host_user() {
            let tmp = tempfile::tempdir().unwrap();
            configure_named(tmp.path(), Some(NAMED_TOKEN), Some("mcp.contoh.com"));
            write_state(tmp.path(), &TunnelState::new(Phase::Running, Some("mcp.contoh.com".into()), None));
            let runner = Runner::new(tmp.path());
            assert_eq!(read_state(tmp.path()), TunnelState::default());
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), Some("mcp.contoh.com"));
            drop(runner);
        }

        #[test]
        fn mulai_ulang_dan_ganti_port_memakai_proses_baru_dengan_alamat_baru() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), WORKS);
            configure(tmp.path(), |_| {});
            let mut runner = Runner::new(tmp.path());
            let first = tick_until(&mut runner, tmp.path(), "berjalan", |s| s.phase == Phase::Running);
            let old_pid = pid_of(&script);

            change(tmp.path(), |a| a.restart_tunnel());
            let second = tick_until(&mut runner, tmp.path(), "alamat baru", |s| {
                s.phase == Phase::Running && s.host != first.host
            });
            assert!(!alive(&old_pid));
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), second.host.as_deref());

            remote::update(tmp.path(), |a| a.set_port(9100)).unwrap();
            let third = tick_until(&mut runner, tmp.path(), "port baru", |s| {
                s.phase == Phase::Running && s.host != second.host
            });
            let args = std::fs::read_to_string(format!("{}.args", script.display())).unwrap();
            assert!(args.contains("http://127.0.0.1:9100"), "{args}");
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), third.host.as_deref());
        }

        #[test]
        fn gagal_dicatat_dan_dicoba_lagi_setelah_jeda_bukan_terus_menerus() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(
                tmp.path(),
                r#"echo run >> "$0.runs"
echo "2026 ERR Failed to dial a quic connection" >&2
exit 1"#,
            );
            configure(tmp.path(), |_| {});
            let mut runner = Runner::new(tmp.path()).with_timing(Duration::from_millis(400), URL_TIMEOUT);
            let state = tick_until(&mut runner, tmp.path(), "gagal", |s| s.phase == Phase::Failed);
            let message = state.message.unwrap();
            assert!(message.contains("kode 1") && message.contains("Failed to dial"), "{message}");

            let runs = || std::fs::read_to_string(format!("{}.runs", script.display())).unwrap().lines().count();
            for _ in 0..5 {
                runner.tick();
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(runs(), 1, "tidak boleh dijalankan ulang sebelum jeda habis");
            tick_until(&mut runner, tmp.path(), "percobaan kedua", |_| runs() >= 2);
        }

        #[test]
        fn tanpa_alamat_dalam_batas_waktu_dianggap_gagal_dan_proses_dihentikan() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), "echo $$ > \"$0.pid\"\necho 'INF menyambung' >&2\nexec sleep 60");
            configure(tmp.path(), |_| {});
            let mut runner = Runner::new(tmp.path()).with_timing(Duration::from_secs(30), Duration::from_millis(300));
            let state = tick_until(&mut runner, tmp.path(), "gagal", |s| s.phase == Phase::Failed);
            assert!(state.message.unwrap().contains("belum mendapat alamat"));
            assert!(!alive(&pid_of(&script)));
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), None);
        }

        #[test]
        fn tanpa_cloudflared_atau_saat_mcp_mati_tidak_ada_yang_dijalankan() {
            let tmp = tempfile::tempdir().unwrap();
            configure(tmp.path(), |_| {});
            let mut runner = Runner::new(tmp.path());
            runner.tick();
            let state = read_state(tmp.path());
            assert_eq!(state.phase, Phase::Failed);
            assert!(state.message.unwrap().contains("belum terpasang"));

            let script = fake_cloudflared(tmp.path(), WORKS);
            change(tmp.path(), |a| a.set_enabled(false));
            let mut runner = Runner::new(tmp.path());
            for _ in 0..3 {
                runner.tick();
            }
            assert_eq!(read_state(tmp.path()), TunnelState::default());
            assert!(!Path::new(&format!("{}.pid", script.display())).exists());

            // Tanpa token pun tidak jalan, walau MCP dan tunnel diminta.
            let tmp2 = tempfile::tempdir().unwrap();
            let script2 = fake_cloudflared(tmp2.path(), WORKS);
            remote::update(tmp2.path(), |a| {
                a.set_enabled(true);
                a.set_tunnel(true);
                Ok(())
            })
            .unwrap();
            let mut runner2 = Runner::new(tmp2.path());
            runner2.tick();
            assert!(!Path::new(&format!("{}.pid", script2.display())).exists());
        }

        #[test]
        fn daemon_berhenti_mematikan_tunnel_dan_menghapus_alamatnya() {
            let tmp = tempfile::tempdir().unwrap();
            let script = fake_cloudflared(tmp.path(), WORKS);
            configure(tmp.path(), |_| {});
            let mut runner = Runner::new(tmp.path());
            tick_until(&mut runner, tmp.path(), "berjalan", |s| s.phase == Phase::Running);
            let pid = pid_of(&script);
            drop(runner);
            assert!(!alive(&pid));
            assert_eq!(read_state(tmp.path()), TunnelState::default());
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), None);
        }

        #[test]
        fn host_buatan_user_tidak_dihapus_dan_sisa_daemon_lama_dibersihkan() {
            let tmp = tempfile::tempdir().unwrap();
            fake_cloudflared(tmp.path(), WORKS);
            configure(tmp.path(), |a| a.set_public_host(Some("punya-saya.example.com")).unwrap());
            let mut runner = Runner::new(tmp.path());
            tick_until(&mut runner, tmp.path(), "berjalan", |s| s.phase == Phase::Running);
            // Tunnel menimpa host (itu perilaku yang dijelaskan di UI); lalu user mengisi host sendiri.
            remote::update(tmp.path(), |a| a.set_public_host(Some("punya-saya.example.com"))).unwrap();
            change(tmp.path(), |a| a.set_tunnel(false));
            runner.tick();
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), Some("punya-saya.example.com"));
            drop(runner);

            // Daemon lama mati paksa: keadaan Running dan alamat tunnel tertinggal.
            write_state(
                tmp.path(),
                &TunnelState::new(Phase::Running, Some("lama-1.trycloudflare.com".into()), None),
            );
            remote::update(tmp.path(), |a| a.set_public_host(Some("lama-1.trycloudflare.com"))).unwrap();
            let _fresh = Runner::new(tmp.path());
            assert_eq!(remote::load(tmp.path()).unwrap().public_host(), None);
            assert_eq!(read_state(tmp.path()), TunnelState::default());
        }
    }
}
