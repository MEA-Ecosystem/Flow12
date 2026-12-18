//! Pengaturan akses MCP jarak jauh: nyala/mati, port, host publik, token, dan
//! daftar workflow yang boleh dipakai AI dari luar komputer ini.
//!
//! Semuanya disimpan di `<data_dir>/remote-access.json` (0600 di Unix),
//! terpisah dari file workflow, jadi tidak ikut terekspor atau terimpor.
//! Bawaannya mati, tanpa token, dan tanpa workflow yang diizinkan. Impor
//! selalu membuat ID baru, sehingga workflow kiriman orang lain tidak pernah
//! otomatis masuk daftar ini.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Port lokal bawaan server MCP jarak jauh (hanya 127.0.0.1).
pub const DEFAULT_PORT: u16 = 7821;

fn default_port() -> u16 {
    DEFAULT_PORT
}

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("gagal membaca {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("gagal menulis {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("isi {path} tidak valid: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

/// Cara MCP jarak jauh dijangkau dari internet.
///
/// - `Try`: quick tunnel cloudflared, tanpa akun; alamatnya berganti tiap tunnel dinyalakan.
/// - `Normal`: tunnel milik akun user (Cloudflare atau Tailscale); alamatnya tetap.
///
/// Mode "server" (lewat server MEA Ecosystem) belum ada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Try,
    Normal,
}

/// Penyedia tunnel untuk mode `Normal`. Tidak berpengaruh di mode `Try`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    #[default]
    Cloudflare,
    Tailscale,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAccess {
    #[serde(default)]
    enabled: bool,
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    public_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    #[serde(default)]
    workflows: BTreeSet<Uuid>,
    /// User ingin tunnel cloudflared dijalankan daemon (hanya berlaku saat MCP jarak jauh aktif).
    #[serde(default)]
    tunnel: bool,
    /// Dinaikkan UI untuk meminta tunnel dimulai ulang; daemon membandingkannya tiap putaran.
    #[serde(default)]
    tunnel_generation: u64,
    /// Cara menjangkau server dari internet. File lama tanpa kolom ini dianggap `try`.
    #[serde(default)]
    mode: Mode,
    /// Penyedia tunnel untuk mode `normal`.
    #[serde(default)]
    provider: Provider,
    /// User ingin tunnel bernama (mode `normal`, Cloudflare) dijalankan daemon.
    /// Terpisah dari `tunnel` supaya pindah mode tidak menyalakan tunnel tanpa persetujuan baru.
    #[serde(default)]
    named_tunnel: bool,
    /// Token tunnel dari dashboard Cloudflare. Rahasia: hanya dipakai daemon, tidak pernah ikut ke status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tunnel_token: Option<String>,
}

impl Default for RemoteAccess {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_PORT,
            public_host: None,
            token: None,
            workflows: BTreeSet::new(),
            tunnel: false,
            tunnel_generation: 0,
            mode: Mode::Try,
            provider: Provider::Cloudflare,
            named_tunnel: false,
            tunnel_token: None,
        }
    }
}

/// Token tidak pernah ikut tercetak ke log atau pesan tes.
impl fmt::Debug for RemoteAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteAccess")
            .field("enabled", &self.enabled)
            .field("port", &self.port)
            .field("public_host", &self.public_host)
            .field("token", &self.token.as_ref().map(|_| "<tersembunyi>"))
            .field("workflows", &self.workflows)
            .field("tunnel", &self.tunnel)
            .field("mode", &self.mode)
            .field("provider", &self.provider)
            .field("named_tunnel", &self.named_tunnel)
            .field("tunnel_token", &self.tunnel_token.as_ref().map(|_| "<tersembunyi>"))
            .finish()
    }
}

impl RemoteAccess {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Berpindah mode tidak menyentuh host publik; tunnel quick yang sedang
    /// jalan dihentikan daemon sendiri (dan alamat miliknya dihapus).
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    /// Mengganti penyedia mematikan niat `named_tunnel`: tunnel di penyedia baru
    /// tidak boleh menyala tanpa persetujuan baru dari user.
    pub fn set_provider(&mut self, provider: Provider) {
        if self.provider != provider {
            self.provider = provider;
            self.named_tunnel = false;
        }
    }

    pub fn named_tunnel(&self) -> bool {
        self.named_tunnel
    }

    pub fn set_named_tunnel(&mut self, wanted: bool) {
        self.named_tunnel = wanted;
    }

    pub fn tunnel_token(&self) -> Option<&str> {
        self.tunnel_token.as_deref()
    }

    /// Menerima token mentah maupun seluruh perintah yang ditampilkan dashboard
    /// Cloudflare (token diambil dari kata terakhir). `None` menghapusnya.
    pub fn set_tunnel_token(&mut self, input: Option<&str>) -> Result<(), String> {
        self.tunnel_token = input.map(normalize_tunnel_token).transpose()?;
        Ok(())
    }

    pub fn tunnel(&self) -> bool {
        self.tunnel
    }

    pub fn set_tunnel(&mut self, wanted: bool) {
        self.tunnel = wanted;
    }

    pub fn tunnel_generation(&self) -> u64 {
        self.tunnel_generation
    }

    /// Meminta daemon memulai ulang tunnel (alamat quick tunnel akan berganti).
    pub fn restart_tunnel(&mut self) {
        self.tunnel_generation = self.tunnel_generation.wrapping_add(1);
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Port di bawah 1024 ditolak: butuh hak istimewa dan bentrok dengan layanan sistem.
    pub fn set_port(&mut self, port: u16) -> Result<(), String> {
        if port < 1024 {
            return Err("port harus antara 1024 dan 65535".into());
        }
        self.port = port;
        Ok(())
    }

    /// Host publik dari tunnel, tanpa skema dan path (mis. `mesin.tailnet.ts.net`).
    pub fn public_host(&self) -> Option<&str> {
        self.public_host.as_deref()
    }

    /// Menerima URL lengkap maupun host saja; `None` menghapusnya.
    pub fn set_public_host(&mut self, input: Option<&str>) -> Result<(), String> {
        self.public_host = input.map(normalize_public_host).transpose()?;
        Ok(())
    }

    /// URL yang dimasukkan ke konektor AI, kalau host publik sudah diatur.
    pub fn connector_url(&self) -> Option<String> {
        self.public_host.as_ref().map(|host| format!("https://{host}/mcp"))
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Membuat token bila belum ada.
    pub fn ensure_token(&mut self) -> &str {
        self.token.get_or_insert_with(generate_token)
    }

    /// Mengganti token. Konektor di sisi AI harus dihapus dan ditambah ulang.
    pub fn new_token(&mut self) -> &str {
        self.token.insert(generate_token())
    }

    pub fn allows(&self, id: Uuid) -> bool {
        self.workflows.contains(&id)
    }

    /// `true` kalau sebelumnya belum diizinkan.
    pub fn allow(&mut self, id: Uuid) -> bool {
        self.workflows.insert(id)
    }

    /// `true` kalau sebelumnya diizinkan.
    pub fn deny(&mut self, id: Uuid) -> bool {
        self.workflows.remove(&id)
    }

    pub fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.workflows.iter().copied()
    }

    /// Ringkasan untuk UI. Token sengaja tidak ikut: UI memintanya terpisah,
    /// hanya saat user menekan tombol tampilkan atau salin.
    pub fn status(&self) -> RemoteStatus {
        RemoteStatus {
            enabled: self.enabled,
            port: self.port,
            public_host: self.public_host.clone(),
            connector_url: self.connector_url(),
            has_token: self.token.is_some(),
            workflows: self.workflows.iter().copied().collect(),
            tunnel: self.tunnel,
            mode: self.mode,
            provider: self.provider,
            named_tunnel: self.named_tunnel,
            has_tunnel_token: self.tunnel_token.is_some(),
        }
    }
}

/// Pengaturan akses jarak jauh untuk ditampilkan di UI (tanpa token).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoteStatus {
    pub enabled: bool,
    pub port: u16,
    pub public_host: Option<String>,
    pub connector_url: Option<String>,
    pub has_token: bool,
    pub workflows: Vec<Uuid>,
    pub tunnel: bool,
    pub mode: Mode,
    pub provider: Provider,
    pub named_tunnel: bool,
    pub has_tunnel_token: bool,
}

/// Token tunnel Cloudflare dari masukan user. Dashboard menampilkan perintah
/// pasang lengkap (`... service install eyJ...`), jadi kata terakhir yang
/// diambil, tanpa tanda kutip. Hanya karakter base64 dan batas panjang yang wajar.
pub fn normalize_tunnel_token(input: &str) -> Result<String, String> {
    let token = input
        .split_whitespace()
        .last()
        .unwrap_or("")
        .trim_matches(|c| c == '"' || c == '\'');
    let valid = (20..=4096).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'+' | b'/' | b'.'));
    if valid {
        Ok(token.to_string())
    } else {
        Err("token tunnel tidak valid; salin token lengkap dari dashboard Cloudflare".into())
    }
}

/// `f12_` + dua UUID v4 tanpa tanda hubung: 244 bit acak dari RNG sistem operasi.
fn generate_token() -> String {
    format!("f12_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Mengubah masukan user (URL atau host) menjadi host huruf kecil yang siap
/// dibandingkan dengan header `Host`. Hanya https; port 443 dibuang karena
/// klien tidak mencantumkannya.
pub fn normalize_public_host(input: &str) -> Result<String, String> {
    let lower = input.trim().to_ascii_lowercase();
    if lower.starts_with("http://") {
        return Err("URL publik harus https".into());
    }
    let rest = lower.strip_prefix("https://").unwrap_or(&lower);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (name, port) = match host.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host, None),
    };
    if let Some(port) = port {
        let valid = port.len() <= 5
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|p| p > 0);
        if !valid {
            return Err("port pada URL publik tidak valid".into());
        }
    }
    let valid_name = !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    if !valid_name {
        return Err("nama host tidak valid".into());
    }
    Ok(if port == Some("443") { name.to_string() } else { host.to_string() })
}

/// Baca, ubah, simpan: dipakai UI desktop. Daemon membaca ulang file ini
/// tiap beberapa detik, jadi perubahan berlaku tanpa IPC dan tanpa daemon
/// harus menyala saat pengaturan diubah. Kalau `change` gagal, tidak ada
/// yang ditulis.
pub fn update<T>(
    root: &Path,
    change: impl FnOnce(&mut RemoteAccess) -> Result<T, String>,
) -> Result<T, String> {
    let mut access = load(root).map_err(|e| e.to_string())?;
    let out = change(&mut access)?;
    save(root, &access).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Apakah ada yang mendengarkan di port lokal itu (artinya server MCP
/// jarak jauh sedang berjalan). Koneksi kosong ditutup server tanpa balasan.
pub fn is_listening(port: u16) -> bool {
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use std::time::Duration;
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

fn path(root: &Path) -> PathBuf {
    root.join("remote-access.json")
}

/// File belum ada berarti pengaturan bawaan. File rusak adalah error; pemanggil
/// yang melayani AI harus menganggapnya sebagai "tidak ada yang boleh".
pub fn load(root: &Path) -> Result<RemoteAccess, RemoteError> {
    let path = path(root);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RemoteAccess::default()),
        Err(source) => return Err(RemoteError::Read { path, source }),
    };
    serde_json::from_str(&text).map_err(|source| RemoteError::Parse { path, source })
}

/// Ditulis lewat file sementara (0600) lalu diganti, supaya tidak pernah
/// setengah tertulis dan token tidak pernah sempat terbaca pihak lain.
pub fn save(root: &Path, access: &RemoteAccess) -> Result<(), RemoteError> {
    let path = path(root);
    let write_err = |source| RemoteError::Write {
        path: path.clone(),
        source,
    };
    std::fs::create_dir_all(root).map_err(write_err)?;
    let json = serde_json::to_string_pretty(access).map_err(|source| RemoteError::Parse {
        path: path.clone(),
        source,
    })?;
    let tmp = root.join("remote-access.json.tmp");
    let _ = std::fs::remove_file(&tmp);
    crate::auth::write_private(&tmp, &json).map_err(write_err)?;
    std::fs::rename(&tmp, &path).map_err(write_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bawaannya_mati_kosong_dan_menolak_semua() {
        let tmp = tempfile::tempdir().unwrap();
        let access = load(tmp.path()).unwrap();
        assert!(!access.enabled());
        assert_eq!(access.port(), DEFAULT_PORT);
        assert!(access.token().is_none() && access.public_host().is_none());
        assert!(!access.allows(Uuid::new_v4()));
        assert_eq!(access.ids().count(), 0);
    }

    #[test]
    fn file_dari_fase_1_hanya_berisi_daftar_dan_tetap_terbaca() {
        let tmp = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        std::fs::write(path(tmp.path()), format!(r#"{{"workflows":["{id}"]}}"#)).unwrap();
        let access = load(tmp.path()).unwrap();
        assert!(access.allows(id));
        assert!(!access.enabled());
        assert_eq!(access.port(), DEFAULT_PORT);
    }

    #[test]
    fn izin_tersimpan_dan_bisa_dicabut() {
        let tmp = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();

        let mut access = load(tmp.path()).unwrap();
        assert!(access.allow(id));
        assert!(!access.allow(id), "mengizinkan dua kali tidak mengubah apa pun");
        save(tmp.path(), &access).unwrap();

        let mut access = load(tmp.path()).unwrap();
        assert!(access.allows(id));
        assert!(access.deny(id));
        assert!(!access.deny(id));
        save(tmp.path(), &access).unwrap();
        assert!(!load(tmp.path()).unwrap().allows(id));
    }

    #[test]
    fn pengaturan_tersimpan_utuh() {
        let tmp = tempfile::tempdir().unwrap();
        let mut access = RemoteAccess::default();
        access.set_enabled(true);
        access.set_port(9000).unwrap();
        access.set_public_host(Some("https://Mesin.Tailnet.ts.net/mcp")).unwrap();
        let token = access.ensure_token().to_string();
        save(tmp.path(), &access).unwrap();

        let loaded = load(tmp.path()).unwrap();
        assert!(loaded.enabled());
        assert_eq!(loaded.port(), 9000);
        assert_eq!(loaded.public_host(), Some("mesin.tailnet.ts.net"));
        assert_eq!(loaded.connector_url().as_deref(), Some("https://mesin.tailnet.ts.net/mcp"));
        assert_eq!(loaded.token(), Some(token.as_str()));
    }

    #[test]
    fn pengaturan_tunnel_tersimpan_dan_file_lama_tetap_terbaca() {
        let tmp = tempfile::tempdir().unwrap();
        let mut access = RemoteAccess::default();
        assert!(!access.tunnel() && access.tunnel_generation() == 0 && !access.status().tunnel);
        access.set_tunnel(true);
        access.restart_tunnel();
        access.restart_tunnel();
        save(tmp.path(), &access).unwrap();
        let loaded = load(tmp.path()).unwrap();
        assert!(loaded.tunnel() && loaded.status().tunnel);
        assert_eq!(loaded.tunnel_generation(), 2);

        // File dari sebelum fitur tunnel: tidak ada kedua kolom itu.
        std::fs::write(path(tmp.path()), r#"{"enabled":true,"port":7821}"#).unwrap();
        let old = load(tmp.path()).unwrap();
        assert!(old.enabled() && !old.tunnel() && old.tunnel_generation() == 0);
    }

    #[test]
    fn mode_bawaan_try_dan_file_lama_tanpa_kolom_mode_tetap_terbaca() {
        let tmp = tempfile::tempdir().unwrap();
        let fresh = RemoteAccess::default();
        assert_eq!((fresh.mode(), fresh.provider()), (Mode::Try, Provider::Cloudflare));

        std::fs::write(path(tmp.path()), r#"{"enabled":true,"port":7821,"tunnel":true}"#).unwrap();
        let old = load(tmp.path()).unwrap();
        assert_eq!((old.mode(), old.provider()), (Mode::Try, Provider::Cloudflare));
        assert!(old.tunnel(), "pengaturan lama tidak berubah");
    }

    #[test]
    fn mode_dan_provider_tersimpan_dan_muncul_di_status() {
        let tmp = tempfile::tempdir().unwrap();
        let mut access = RemoteAccess::default();
        access.set_mode(Mode::Normal);
        access.set_provider(Provider::Tailscale);
        save(tmp.path(), &access).unwrap();

        let text = std::fs::read_to_string(path(tmp.path())).unwrap();
        assert!(text.contains(r#""mode": "normal""#) && text.contains(r#""provider": "tailscale""#), "{text}");
        let loaded = load(tmp.path()).unwrap();
        assert_eq!((loaded.mode(), loaded.provider()), (Mode::Normal, Provider::Tailscale));
        let json = serde_json::to_value(loaded.status()).unwrap();
        assert_eq!((json["mode"].as_str(), json["provider"].as_str()), (Some("normal"), Some("tailscale")));
    }

    #[test]
    fn ganti_penyedia_mematikan_niat_tunnel_tapi_memilih_yang_sama_tidak() {
        let mut access = RemoteAccess::default();
        access.set_named_tunnel(true);
        access.set_provider(Provider::Cloudflare);
        assert!(access.named_tunnel(), "penyedia sama: tidak berubah");
        access.set_provider(Provider::Tailscale);
        assert!(!access.named_tunnel(), "penyedia baru tidak boleh menyala sendiri");
    }

    #[test]
    fn mode_tidak_dikenal_adalah_error_bukan_diam_diam_try() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(path(tmp.path()), r#"{"mode":"server"}"#).unwrap();
        assert!(matches!(load(tmp.path()), Err(RemoteError::Parse { .. })));
    }

    const CF_TOKEN: &str = "eyJhIjoiYWJjZGVmMDEyMzQ1Njc4OSIsInQiOiIxMjM0IiwicyI6IndpbGwifQ==";

    #[test]
    fn token_tunnel_diambil_dari_perintah_yang_ditempel_dan_tidak_bocor() {
        let mut access = RemoteAccess::default();
        access.set_tunnel_token(Some(&format!("  sudo cloudflared service install {CF_TOKEN}  "))).unwrap();
        assert_eq!(access.tunnel_token(), Some(CF_TOKEN));
        access.set_tunnel_token(Some(&format!("\"{CF_TOKEN}\""))).unwrap();
        assert_eq!(access.tunnel_token(), Some(CF_TOKEN));

        assert!(!format!("{access:?}").contains(CF_TOKEN), "Debug tidak boleh memuat token");
        let status = access.status();
        assert!(status.has_tunnel_token);
        assert!(!serde_json::to_string(&status).unwrap().contains(CF_TOKEN));

        access.set_tunnel_token(None).unwrap();
        assert!(!access.status().has_tunnel_token);
    }

    #[test]
    fn token_tunnel_tidak_valid_ditolak_dan_nilai_lama_tetap() {
        let mut access = RemoteAccess::default();
        access.set_tunnel_token(Some(CF_TOKEN)).unwrap();
        for bad in ["", "   ", "pendek", "token dengan simbol aneh!!!!!!!!!!!!!!!!!!!!!!!"] {
            assert!(access.set_tunnel_token(Some(bad)).is_err(), "{bad:?}");
        }
        assert_eq!(access.tunnel_token(), Some(CF_TOKEN));
    }

    #[test]
    fn token_tunnel_tersimpan_di_file_0600_dan_file_lama_tanpa_kolomnya_terbaca() {
        let tmp = tempfile::tempdir().unwrap();
        let mut access = RemoteAccess::default();
        access.set_tunnel_token(Some(CF_TOKEN)).unwrap();
        access.set_named_tunnel(true);
        save(tmp.path(), &access).unwrap();
        let loaded = load(tmp.path()).unwrap();
        assert_eq!((loaded.tunnel_token(), loaded.named_tunnel()), (Some(CF_TOKEN), true));

        std::fs::write(path(tmp.path()), r#"{"enabled":true}"#).unwrap();
        let old = load(tmp.path()).unwrap();
        assert_eq!((old.tunnel_token(), old.named_tunnel()), (None, false));
    }

    #[test]
    fn token_acak_berformat_tetap_dan_tidak_bocor_lewat_debug() {
        let mut access = RemoteAccess::default();
        let first = access.ensure_token().to_string();
        assert!(first.starts_with("f12_") && first.len() == 68, "{first}");
        assert!(first[4..].bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(access.ensure_token(), first, "ensure_token tidak mengganti token yang ada");
        let second = access.new_token().to_string();
        assert_ne!(first, second);
        assert!(!format!("{access:?}").contains(&second));
    }

    #[test]
    fn host_publik_dinormalkan_dan_masukan_aneh_ditolak() {
        assert_eq!(normalize_public_host("https://Demo.Example.com/mcp").unwrap(), "demo.example.com");
        assert_eq!(normalize_public_host("demo.example.com").unwrap(), "demo.example.com");
        assert_eq!(normalize_public_host("a.ts.net:8443").unwrap(), "a.ts.net:8443");
        assert_eq!(normalize_public_host("https://a.ts.net:443").unwrap(), "a.ts.net");
        for bad in ["", "http://x.com", "a b.com", "-x.com", "x..com", "x.com:0", "x.com:abc", "x.com:99999", "user@x.com"] {
            assert!(normalize_public_host(bad).is_err(), "seharusnya ditolak: {bad:?}");
        }
    }

    #[test]
    fn port_di_bawah_1024_ditolak() {
        let mut access = RemoteAccess::default();
        assert!(access.set_port(80).is_err());
        assert!(access.set_port(1024).is_ok() && access.set_port(65535).is_ok());
    }

    #[test]
    fn file_rusak_adalah_error_bukan_pengaturan_bawaan_diam_diam() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(path(tmp.path()), "{ rusak").unwrap();
        assert!(matches!(load(tmp.path()), Err(RemoteError::Parse { .. })));
    }

    #[test]
    fn status_tidak_memuat_token_tapi_tahu_ada_tidaknya() {
        let mut access = RemoteAccess::default();
        assert!(!access.status().has_token);
        let token = access.ensure_token().to_string();
        let id = Uuid::new_v4();
        access.allow(id);
        access.set_public_host(Some("a.ts.net")).unwrap();
        let status = access.status();
        assert!(status.has_token && !status.enabled);
        assert_eq!(status.workflows, vec![id]);
        assert_eq!(status.connector_url.as_deref(), Some("https://a.ts.net/mcp"));
        let json = serde_json::to_string(&status).unwrap();
        assert!(!json.contains(&token) && !json.contains("token\":\""), "{json}");
    }

    #[test]
    fn update_menyimpan_perubahan_dan_membatalkan_kalau_gagal() {
        let tmp = tempfile::tempdir().unwrap();
        update(tmp.path(), |a| {
            a.set_enabled(true);
            a.set_port(9100)
        })
        .unwrap();
        let loaded = load(tmp.path()).unwrap();
        assert!(loaded.enabled() && loaded.port() == 9100);

        // Port ditolak: perubahan lain di blok yang sama tidak ikut tertulis.
        let err = update(tmp.path(), |a| {
            a.set_enabled(false);
            a.set_port(80)
        })
        .unwrap_err();
        assert!(err.contains("1024"), "{err}");
        assert!(load(tmp.path()).unwrap().enabled());
    }

    #[test]
    fn update_menolak_file_rusak_tanpa_menimpanya() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(path(tmp.path()), "{ rusak").unwrap();
        assert!(update(tmp.path(), |a| {
            a.set_enabled(true);
            Ok(())
        })
        .is_err());
        assert_eq!(std::fs::read_to_string(path(tmp.path())).unwrap(), "{ rusak");
    }

    #[test]
    fn port_yang_tidak_didengarkan_dilaporkan_mati() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(is_listening(port));
        drop(listener);
        assert!(!is_listening(port));
    }

    #[cfg(unix)]
    #[test]
    fn file_pengaturan_hanya_bisa_dibaca_pemilik() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        save(tmp.path(), &RemoteAccess::default()).unwrap();
        let mode = std::fs::metadata(path(tmp.path())).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
