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

/// URL dasar Supabase project MEA Ecosystem (project `behpwdodkzbyuaguwubp`).
/// Sengaja hardcode di sini (bukan dibaca dari `shared/config/supabase.js`
/// seperti produk web MEA lain) karena daemon Rust bukan browser — lihat
/// `docs/architecture.md` bagian "Auth MEA Ecosystem" untuk alasan lengkap.
/// Kalau project Supabase pernah berpindah lagi, nilai ini yang diubah.
const SUPABASE_URL: &str = "https://behpwdodkzbyuaguwubp.supabase.co";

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

fn post_json(path: &str, body: &str) -> Result<String, AuthError> {
    let url = format!(
        "{SUPABASE_URL}/functions/v1/flow12-auth-exchange/{path}"
    );
    let agent: Agent = Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();

    let request = Request::builder()
        .method("POST")
        .uri(&url)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .map_err(|e| AuthError::Exchange(e.to_string()))?;

    let mut response = agent
        .run(request)
        .map_err(|e| AuthError::Exchange(format!("tidak bisa menghubungi server: {e}")))?;

    let status = response.status();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| AuthError::Exchange(e.to_string()))?;

    if !status.is_success() {
        let message = serde_json::from_str::<ExchangeErrorBody>(&text)
            .map(|b| b.error)
            .unwrap_or(text);
        return Err(AuthError::Exchange(message));
    }
    Ok(text)
}

/// Menukar *one-time code* (dari `flow12://auth/callback?code=...`) jadi
/// token asli, lalu menyimpannya. Dipanggil daemon setelah UI menangkap
/// URL callback lewat deep link.
pub fn exchange_code(root: &Path, code: &str) -> Result<Session, AuthError> {
    let body = serde_json::json!({ "code": code }).to_string();
    let text = post_json("exchange", &body)?;

    let parsed: ExchangeResponse =
        serde_json::from_str(&text).map_err(|e| AuthError::Exchange(e.to_string()))?;

    let session = Session {
        access_token: parsed.access_token,
        refresh_token: parsed.refresh_token,
    };
    save(root, &session)?;
    Ok(session)
}

/// Lokasi direktori data default (dipakai UI saat memanggil daemon lewat
/// IPC, sama seperti `storage::data_dir` dipakai modul lain).
pub fn default_root() -> Result<PathBuf, AuthError> {
    data_dir().map_err(|_| AuthError::NoDataDir)
}
