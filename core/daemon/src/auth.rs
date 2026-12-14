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

/// Menyimpan sesi ke disk. Permission dikunci hanya pemilik (0600 di Unix),
/// mengikuti pola yang sama dengan socket IPC di `ipc.rs`.
fn save(root: &Path, session: &Session) -> Result<(), AuthError> {
    std::fs::create_dir_all(root).map_err(|source| AuthError::Write {
        path: root.to_path_buf(),
        source,
    })?;
    let path = session_path(root);
    let json = serde_json::to_string_pretty(session).map_err(|source| AuthError::Parse {
        path: path.clone(),
        source,
    })?;
    std::fs::write(&path, json).map_err(|source| AuthError::Write {
        path: path.clone(),
        source,
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let only_owner = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&path, only_owner).map_err(|source| AuthError::Write {
            path: path.clone(),
            source,
        })?;
    }

    Ok(())
}

/// Menghapus sesi tersimpan (logout). Tidak error kalau memang belum login.
pub fn logout(root: &Path) -> Result<(), AuthError> {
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
    let agent: Agent = Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();

    let mut response = agent
        .run(request)
        .map_err(|e| AuthError::Exchange(format!("tidak bisa menghubungi server: {e}")))?;

    let ok = response.status().is_success();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| AuthError::Exchange(e.to_string()))?;
    Ok((ok, text))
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
    let mut session = load(root)?.ok_or(AuthError::NotLoggedIn)?;

    let auth_user_url = format!("{SUPABASE_URL}/auth/v1/user");
    let auth_text = get_authed(&auth_user_url, &session.access_token)?;
    let auth_user: AuthUserResponse =
        serde_json::from_str(&auth_text).map_err(|e| AuthError::Exchange(e.to_string()))?;
    let metadata = auth_user.user_metadata.unwrap_or_default();
    let google_avatar = metadata.avatar_url;

    let users_url = format!(
        "{SUPABASE_URL}/rest/v1/users?select=display_name,username,email,avatar_url&auth_id=eq.{}",
        urlencode_eq_value(&auth_user.id)
    );
    let users_text = get_authed(&users_url, &session.access_token)?;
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

    session.profile = Some(profile.clone());
    save(root, &session)?;
    Ok(profile)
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
