//! Login akun MEA Ecosystem untuk fitur lanjutan Flow12 (MCP remote).
//!
//! Alur lengkap (lihat juga `docs/architecture.md`):
//! 1. UI buka browser eksternal ke `https://meaecosystem.com/auth/login/?next=flow12://auth/callback`.
//! 2. User login seperti biasa di browser (sistem auth MEA Ecosystem,
//!    tidak diubah sama sekali oleh Flow12).
//! 3. `auth/callback` di sisi web menukar session yang baru saja login
//!    jadi *one-time code* pendek (lewat Edge Function
//!    `flow12-auth-exchange/generate`), lalu redirect OS ke
//!    `flow12://auth/callback?code=XXXX` — token ASLI tidak pernah ikut
//!    di URL custom-scheme ini.
//! 4. OS membuka/memfokuskan Flow12 membawa URL itu. UI (Tauri) menangkap
//!    `code`-nya lewat plugin deep-link, lalu kirim ke daemon lewat IPC
//!    (`Request::AuthCallback`).
//! 5. Modul ini (dipanggil daemon) menukar `code` itu ke token asli lewat
//!    `flow12-auth-exchange/exchange`, lalu menyimpannya di disk.
//!
//! Token TIDAK PERNAH melalui jaringan selain langsung ke Supabase —
//! daemon tidak mengirim token ke pihak ketiga mana pun.

use crate::storage::data_dir;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use ureq::http::Request;
use ureq::Agent;

const TIMEOUT: Duration = Duration::from_secs(15);

/// URL dasar + publishable key Supabase project MEA Ecosystem (project
/// `behpwdodkzbyuaguwubp`). Nilai yang sama persis dengan yang dipakai
/// `shared/config/supabase.js` di Base-Platform. Sengaja hardcode di sini
/// (bukan dibaca dari file itu secara langsung) karena daemon Rust bukan
/// browser — lihat `docs/architecture.md` bagian "Auth MEA Ecosystem"
/// untuk alasan lengkap. Kalau project Supabase pernah berpindah atau
/// key diganti lagi, dua nilai ini yang diubah.
const SUPABASE_URL: &str = "https://behpwdodkzbyuaguwubp.supabase.co";
const SUPABASE_ANON_KEY: &str = "sb_publishable_f2jgHXzY0gC1xKe4a7TPXA_vUvO1DWL";

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("gagal membaca sesi tersimpan di {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("gagal menyimpan sesi ke {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("gagal parse sesi tersimpan di {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("belum login")]
    NotLoggedIn,

    #[error("sesi login sudah berakhir, silakan login lagi")]
    SessionExpired,

    #[error("tukar kode gagal: {0}")]
    Exchange(String),

    #[error("gagal menentukan direktori data aplikasi")]
    NoDataDir,
}

impl From<crate::storage::StorageError> for AuthError {
    fn from(_: crate::storage::StorageError) -> Self {
        AuthError::NoDataDir
    }
}

/// Sesi tersimpan di disk (`<data_dir>/auth-session.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    /// Kapan `access_token` habis (detik Unix). Kosong untuk sesi dari versi
    /// lama atau tepat setelah login; waktunya lalu dibaca dari token itu sendiri.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// Profil ditambahkan belakangan oleh `refresh_profile()` setelah
    /// token didapat -- `None` sampai fetch itu selesai (lihat
    /// `docs/architecture.md`: UI tampilkan inisial dulu sebagai
    /// fallback instan selagi ini masih kosong/sedang diambil, BUKAN
    /// layar kosong/spinner).
    #[serde(default)]
    pub profile: Option<Profile>,
}

/// Data tampilan (nama + avatar) untuk ditampilkan UI. Diambil dari
/// `public.users` (avatar upload sendiri di Account Center) dengan
/// fallback ke `auth.users.user_metadata.avatar_url` (foto dari provider
/// OAuth, mis. Google) -- urutan prioritas PERSIS sama dengan
/// `account/components/navbar.js` di Base-Platform:
/// `user.avatar_url || googlePhoto || null`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub display_name: Option<String>,
    pub username: Option<String>,
    pub email: Option<String>,
    /// Sudah hasil penggabungan avatar_url (DB) || googlePhoto
    /// (user_metadata) || None -- React tinggal pakai ini langsung,
    /// tidak perlu tahu dari mana asalnya.
    pub avatar_url: Option<String>,
}

fn session_path(root: &Path) -> PathBuf {
    root.join("auth-session.json")
}

/// Membaca sesi tersimpan, kalau ada.
pub fn load(root: &Path) -> Result<Option<Session>, AuthError> {
    let path = session_path(root);
    if !path.exists() {
        return Ok(None);
    }
    let content = std::fs::read_to_string(&path).map_err(|source| AuthError::Read {
        path: path.clone(),
        source,
    })?;
    let session = serde_json::from_str(&content).map_err(|source| AuthError::Parse {
        path: path.clone(),
        source,
    })?;
    Ok(Some(session))
}

/// Mencegah dua penulisan sesi berjalan bersamaan di proses ini.
static SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Menyimpan sesi ke disk. Permission dikunci hanya pemilik (0600 di Unix),
/// mengikuti pola yang sama dengan socket IPC di `ipc.rs`.
fn save(root: &Path, session: &Session) -> Result<(), AuthError> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    write_session(root, session)
}

/// Membaca sesi, mengubahnya, lalu menyimpannya tanpa celah di antaranya,
/// supaya perubahan satu pihak (mis. profil) tidak menimpa token baru milik pihak lain.
fn update_session(
    root: &Path,
    change: impl FnOnce(&mut Session),
) -> Result<Session, AuthError> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut session = load(root)?.ok_or(AuthError::NotLoggedIn)?;
    change(&mut session);
    write_session(root, &session)?;
    Ok(session)
}

/// Menulis ke file sementara lalu mengganti file asli, jadi sesi tidak
/// pernah setengah tertulis. File sementara dibuat langsung 0600.
fn write_session(root: &Path, session: &Session) -> Result<(), AuthError> {
    std::fs::create_dir_all(root).map_err(|source| AuthError::Write {
        path: root.to_path_buf(),
        source,
    })?;
    let path = session_path(root);
    let json = serde_json::to_string_pretty(session).map_err(|source| AuthError::Parse {
        path: path.clone(),
        source,
    })?;
    let tmp = root.join("auth-session.json.tmp");
    let _ = std::fs::remove_file(&tmp);
    write_private(&tmp, &json).map_err(|source| AuthError::Write {
        path: tmp.clone(),
        source,
    })?;
    std::fs::rename(&tmp, &path).map_err(|source| AuthError::Write { path, source })
}

pub(crate) fn write_private(path: &Path, content: &str) -> io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

/// Menghapus sesi tersimpan (logout). Tidak error kalau memang belum login.
pub fn logout(root: &Path) -> Result<(), AuthError> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = session_path(root);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(AuthError::Write { path, source }),
    }
}

#[derive(Deserialize)]
struct ExchangeResponse {
    access_token: String,
    refresh_token: String,
}

#[derive(Deserialize)]
struct ExchangeErrorBody {
    error: String,
}

/// Mengirim request dan mengembalikan `(berhasil?, body)`. Mengembalikan
/// bool (bukan `StatusCode` langsung) supaya pemanggil tidak perlu tahu
/// jalur tipe pasti dari re-export `ureq::http` -- cukup `status.is_success()`
/// yang sudah dievaluasi di sini, persis pola yang dipakai `http.rs`.
fn run_request(request: Request<String>) -> Result<(bool, String), AuthError> {
    let (status, text) = run_request_status(request)?;
    Ok(((200..300).contains(&status), text))
}

/// Seperti `run_request`, tapi mengembalikan kode status HTTP-nya.
fn run_request_status(request: Request<String>) -> Result<(u16, String), AuthError> {
    let agent: Agent = Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();

    let mut response = agent
        .run(request)
        .map_err(|e| AuthError::Exchange(format!("tidak bisa menghubungi server: {e}")))?;

    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| AuthError::Exchange(e.to_string()))?;
    Ok((status, text))
}

fn post_exchange(action: &str, body: &str) -> Result<String, AuthError> {
    let url = format!("{SUPABASE_URL}/functions/v1/flow12-auth-exchange/{action}");
    let request = Request::builder()
        .method("POST")
        .uri(&url)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .map_err(|e| AuthError::Exchange(e.to_string()))?;

    let (ok, text) = run_request(request)?;
    if !ok {
        let message = serde_json::from_str::<ExchangeErrorBody>(&text)
            .map(|b| b.error)
            .unwrap_or(text);
        return Err(AuthError::Exchange(message));
    }
    Ok(text)
}

/// GET berautentikasi ke REST API Supabase sendiri (bukan Edge Function
/// flow12-auth-exchange), dipakai `fetch_profile()`. `apikey` memang
/// wajib ada di header (persyaratan PostgREST/GoTrue) walau kita juga
/// sudah kirim token akses user di `Authorization` -- RLS tetap yang
/// menentukan baris mana yang kebaca, `apikey` cuma identifikasi project.
fn get_authed(url: &str, access_token: &str) -> Result<String, AuthError> {
    let request = Request::builder()
        .method("GET")
        .uri(url)
        .header("apikey", SUPABASE_ANON_KEY)
        .header("Authorization", format!("Bearer {access_token}"))
        .body(String::new())
        .map_err(|e| AuthError::Exchange(e.to_string()))?;

    let (ok, text) = run_request(request)?;
    if !ok {
        return Err(AuthError::Exchange(format!("permintaan gagal: {text}")));
    }
    Ok(text)
}

/// Menukar *one-time code* (dari `flow12://auth/callback?code=...`) jadi
/// token asli, lalu menyimpannya. Dipanggil daemon setelah UI menangkap
/// URL callback lewat deep link. Profil (nama/avatar) BELUM diisi di sini
/// -- lihat `refresh_profile()`, dipanggil terpisah supaya login tidak
/// perlu menunggu permintaan tambahan selesai dulu.
pub fn exchange_code(root: &Path, code: &str) -> Result<Session, AuthError> {
    let body = serde_json::json!({ "code": code }).to_string();
    let text = post_exchange("exchange", &body)?;

    let parsed: ExchangeResponse =
        serde_json::from_str(&text).map_err(|e| AuthError::Exchange(e.to_string()))?;

    let session = Session {
        access_token: parsed.access_token,
        refresh_token: parsed.refresh_token,
        expires_at: None,
        profile: None,
    };
    save(root, &session)?;
    Ok(session)
}

#[derive(Deserialize)]
struct AuthUserResponse {
    id: String,
    user_metadata: Option<UserMetadata>,
}

#[derive(Deserialize, Default)]
struct UserMetadata {
    avatar_url: Option<String>,
    full_name: Option<String>,
}

#[derive(Deserialize)]
struct PublicUserRow {
    display_name: Option<String>,
    username: Option<String>,
    email: Option<String>,
    avatar_url: Option<String>,
}

/// Mengambil nama + avatar terbaru dari Supabase lalu menyimpannya ke
/// sesi. Prioritas avatar PERSIS sama dengan `navbar.js` di
/// Base-Platform: `public.users.avatar_url` (upload sendiri di Account
/// Center) dulu, baru fallback ke foto provider OAuth
/// (`auth.users.user_metadata.avatar_url`, mis. foto profil Google).
///
/// Dipanggil terpisah dari `exchange_code()` (bukan bagian dari alur
/// login) supaya bisa dipanggil ulang kapan saja -- nama/avatar bisa
/// berubah setelah login awal (mis. user ganti foto di Account Center).
/// Kegagalan di sini TIDAK menghapus sesi yang sudah ada -- token tetap
/// valid walau profil gagal diambil (mis. koneksi lambat/terputus),
/// hanya saja UI tetap pakai fallback inisial sampai percobaan
/// berikutnya berhasil.
pub fn refresh_profile(root: &Path) -> Result<Profile, AuthError> {
    let access_token = valid_access_token(root)?;

    let auth_user_url = format!("{SUPABASE_URL}/auth/v1/user");
    let auth_text = get_authed(&auth_user_url, &access_token)?;
    let auth_user: AuthUserResponse =
        serde_json::from_str(&auth_text).map_err(|e| AuthError::Exchange(e.to_string()))?;
    let metadata = auth_user.user_metadata.unwrap_or_default();
    let google_avatar = metadata.avatar_url;

    let users_url = format!(
        "{SUPABASE_URL}/rest/v1/users?select=display_name,username,email,avatar_url&auth_id=eq.{}",
        urlencode_eq_value(&auth_user.id)
    );
    let users_text = get_authed(&users_url, &access_token)?;
    let rows: Vec<PublicUserRow> =
        serde_json::from_str(&users_text).map_err(|e| AuthError::Exchange(e.to_string()))?;
    let row = rows.into_iter().next();

    let profile = Profile {
        display_name: row
            .as_ref()
            .and_then(|r| r.display_name.clone())
            .or(metadata.full_name),
        username: row.as_ref().and_then(|r| r.username.clone()),
        email: row.as_ref().and_then(|r| r.email.clone()),
        avatar_url: row
            .as_ref()
            .and_then(|r| r.avatar_url.clone())
            .or(google_avatar),
    };

    update_session(root, |session| session.profile = Some(profile.clone()))?;
    Ok(profile)
}

/// Sisa waktu (detik) di bawah ini membuat access token dianggap perlu diperbarui.
const REFRESH_MARGIN_SECS: i64 = 60;

/// Satu pembaruan token dalam satu waktu. Supabase memutar refresh token
/// (yang lama langsung tidak berlaku), jadi dua pembaruan bersamaan bisa
/// membatalkan sesi. Hanya daemon yang boleh memanggil `valid_access_token`;
/// proses lain (mis. `flow12d mcp`) tidak berbagi kunci ini.
static REFRESH_LOCK: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
struct RefreshResponse {
    access_token: String,
    refresh_token: String,
    #[serde(default)]
    expires_at: Option<i64>,
    #[serde(default)]
    expires_in: Option<i64>,
}

/// Access token yang masih berlaku; diperbarui lewat refresh token bila
/// hampir habis. Kalau Supabase menolak refresh token-nya, sesi dihapus dan
/// hasilnya [`AuthError::SessionExpired`]. Gangguan jaringan atau server
/// mengembalikan error biasa dan sesi dibiarkan, supaya bisa dicoba lagi.
pub fn valid_access_token(root: &Path) -> Result<String, AuthError> {
    valid_access_token_at(root, SUPABASE_URL, chrono::Utc::now().timestamp())
}

fn valid_access_token_at(root: &Path, base_url: &str, now: i64) -> Result<String, AuthError> {
    let session = load(root)?.ok_or(AuthError::NotLoggedIn)?;
    if is_fresh(&session, now) {
        return Ok(session.access_token);
    }

    let _guard = REFRESH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Thread lain mungkin sudah memperbarui selagi kita menunggu kunci.
    let session = load(root)?.ok_or(AuthError::NotLoggedIn)?;
    if is_fresh(&session, now) {
        return Ok(session.access_token);
    }
    refresh(root, base_url, &session.refresh_token, now).map(|s| s.access_token)
}

fn is_fresh(session: &Session, now: i64) -> bool {
    session
        .expires_at
        .or_else(|| jwt_exp(&session.access_token))
        .is_some_and(|exp| exp - now > REFRESH_MARGIN_SECS)
}

fn refresh(
    root: &Path,
    base_url: &str,
    refresh_token: &str,
    now: i64,
) -> Result<Session, AuthError> {
    let request = Request::builder()
        .method("POST")
        .uri(format!("{base_url}/auth/v1/token?grant_type=refresh_token"))
        .header("Content-Type", "application/json")
        .header("apikey", SUPABASE_ANON_KEY)
        .body(serde_json::json!({ "refresh_token": refresh_token }).to_string())
        .map_err(|e| AuthError::Exchange(e.to_string()))?;

    let (status, text) = run_request_status(request)?;
    if matches!(status, 400 | 401) {
        logout(root)?;
        return Err(AuthError::SessionExpired);
    }
    if !(200..300).contains(&status) {
        return Err(AuthError::Exchange(format!("server membalas {status}")));
    }
    let parsed: RefreshResponse =
        serde_json::from_str(&text).map_err(|e| AuthError::Exchange(e.to_string()))?;
    update_session(root, |session| {
        session.access_token = parsed.access_token;
        session.refresh_token = parsed.refresh_token;
        session.expires_at = parsed.expires_at.or(parsed.expires_in.map(|s| now + s));
    })
}

/// Waktu habis (`exp`) dari sebuah JWT, tanpa memeriksa tanda tangannya.
/// Hanya dipakai untuk memutuskan kapan memperbarui token, bukan untuk percaya padanya.
fn jwt_exp(token: &str) -> Option<i64> {
    let payload = b64url_decode(token.split('.').nth(1)?)?;
    serde_json::from_slice::<serde_json::Value>(&payload).ok()?["exp"].as_i64()
}

fn b64url_decode(input: &str) -> Option<Vec<u8>> {
    let (mut out, mut buf, mut bits) = (Vec::new(), 0u32, 0u32);
    for c in input.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            b'=' => break,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn urlencode_eq_value(value: &str) -> String {
    // UUID hanya berisi karakter heksadesimal + tanda hubung, sudah aman
    // sebagai query string PostgREST tanpa escaping tambahan -- tapi
    // tetap divalidasi di sini supaya tidak diam-diam menerima nilai
    // lain yang butuh escaping sungguhan kalau fungsi ini dipakai ulang
    // nanti untuk kasus lain.
    if value
        .chars()
        .all(|c| c.is_ascii_hexdigit() || c == '-')
    {
        value.to_string()
    } else {
        // Fallback aman: encode persen untuk karakter non-alfanumerik.
        value
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c.to_string()
                } else {
                    format!("%{:02X}", c as u32)
                }
            })
            .collect()
    }
}

/// Lokasi direktori data default (dipakai UI saat memanggil daemon lewat
/// IPC, sama seperti `storage::data_dir` dipakai modul lain).
pub fn default_root() -> Result<PathBuf, AuthError> {
    data_dir().map_err(|_| AuthError::NoDataDir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJleHAiOjE3MDAwMDAwMDB9.sig";

    fn login(root: &Path, access: &str, expires_at: Option<i64>) {
        let session = Session {
            access_token: access.into(),
            refresh_token: "rt-lama".into(),
            expires_at,
            profile: Some(Profile {
                display_name: Some("Kudo".into()),
                username: None,
                email: None,
                avatar_url: None,
            }),
        };
        save(root, &session).unwrap();
    }

    /// Server palsu yang melayani tepat satu permintaan, lalu mengirim
    /// permintaan yang diterimanya lewat channel.
    fn fake_server(status: u16, body: &'static str) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut data = Vec::new();
            let mut chunk = [0u8; 2048];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                data.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&data).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length || n == 0 {
                        let _ = tx.send(text);
                        break;
                    }
                }
            }
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
        });
        (url, rx)
    }

    const NEW_TOKENS: &str = r#"{"access_token":"baru","refresh_token":"rt-baru","expires_in":3600}"#;
    const NO_NETWORK: &str = "http://127.0.0.1:1";

    #[test]
    fn jwt_dibaca_waktu_habisnya() {
        assert_eq!(jwt_exp(JWT), Some(1_700_000_000));
        assert_eq!(jwt_exp("bukan-jwt"), None);
        assert_eq!(jwt_exp("a.%%.c"), None);
    }

    #[test]
    fn token_yang_masih_berlaku_dipakai_tanpa_jaringan() {
        let tmp = tempfile::tempdir().unwrap();
        login(tmp.path(), "masih-baik", Some(10_000));
        let token = valid_access_token_at(tmp.path(), NO_NETWORK, 1_000).unwrap();
        assert_eq!(token, "masih-baik");

        // Tanpa expires_at (sesi lama): waktunya dibaca dari JWT.
        login(tmp.path(), JWT, None);
        let token = valid_access_token_at(tmp.path(), NO_NETWORK, 1_699_999_000).unwrap();
        assert_eq!(token, JWT);
    }

    #[test]
    fn sesi_lama_tanpa_expires_at_tetap_terbaca() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            session_path(tmp.path()),
            r#"{"access_token":"a","refresh_token":"r"}"#,
        )
        .unwrap();
        let session = load(tmp.path()).unwrap().unwrap();
        assert_eq!(session.expires_at, None);
    }

    #[test]
    fn token_hampir_habis_diperbarui_dan_profil_tetap() {
        let tmp = tempfile::tempdir().unwrap();
        login(tmp.path(), "lama", Some(1_030)); // sisa 30 detik < batas 60
        let (url, request) = fake_server(200, NEW_TOKENS);

        let token = valid_access_token_at(tmp.path(), &url, 1_000).unwrap();
        assert_eq!(token, "baru");

        let sent = request.recv().unwrap();
        assert!(sent.starts_with("POST /auth/v1/token?grant_type=refresh_token"), "{sent}");
        assert!(sent.contains("rt-lama"), "{sent}");
        assert!(sent.to_lowercase().contains("apikey:"), "{sent}");

        let saved = load(tmp.path()).unwrap().unwrap();
        assert_eq!(saved.refresh_token, "rt-baru");
        assert_eq!(saved.expires_at, Some(4_600));
        assert_eq!(saved.profile.unwrap().display_name.as_deref(), Some("Kudo"));
    }

    #[test]
    fn refresh_token_ditolak_menghapus_sesi() {
        let tmp = tempfile::tempdir().unwrap();
        login(tmp.path(), "lama", Some(0));
        let (url, _) = fake_server(400, r#"{"error":"invalid_grant"}"#);

        let result = valid_access_token_at(tmp.path(), &url, 1_000);
        assert!(matches!(result, Err(AuthError::SessionExpired)));
        assert!(load(tmp.path()).unwrap().is_none());
    }

    #[test]
    fn server_error_tidak_menghapus_sesi() {
        let tmp = tempfile::tempdir().unwrap();
        login(tmp.path(), "lama", Some(0));
        let (url, _) = fake_server(503, "maintenance");

        let result = valid_access_token_at(tmp.path(), &url, 1_000);
        assert!(matches!(result, Err(AuthError::Exchange(_))));
        assert_eq!(load(tmp.path()).unwrap().unwrap().refresh_token, "rt-lama");
    }

    #[test]
    fn belum_login_ditolak() {
        let tmp = tempfile::tempdir().unwrap();
        let result = valid_access_token_at(tmp.path(), NO_NETWORK, 1_000);
        assert!(matches!(result, Err(AuthError::NotLoggedIn)));
    }

    /// Server hanya melayani satu permintaan. Kalau kunci tidak bekerja, thread
    /// lain akan mencoba refresh juga dan gagal.
    #[test]
    fn pembaruan_bersamaan_hanya_sekali() {
        let tmp = tempfile::tempdir().unwrap();
        login(tmp.path(), "lama", Some(0));
        let (url, _) = fake_server(200, NEW_TOKENS);

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let (root, url) = (tmp.path().to_path_buf(), url.clone());
                std::thread::spawn(move || valid_access_token_at(&root, &url, 1_000))
            })
            .collect();
        for handle in handles {
            assert_eq!(handle.join().unwrap().unwrap(), "baru");
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_sesi_hanya_bisa_dibaca_pemilik() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        login(tmp.path(), "a", None);
        let mode = std::fs::metadata(session_path(tmp.path())).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(!tmp.path().join("auth-session.json.tmp").exists());
    }
}
