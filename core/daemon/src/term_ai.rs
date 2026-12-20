//! Terminal untuk AI: pengaturan akses dan antrean persetujuan.
//!
//! AI memakai terminal lewat alat MCP (`mcp_terminal.rs`). Dua pengaman ada di
//! sini, dan keduanya hanya bisa diubah dari aplikasi Flow12, tidak lewat MCP:
//!
//! 1. **Mode** (`terminal-ai.json`): `off` (bawaan) menolak semua alat
//!    terminal; `ask` mengizinkannya tapi tiap perintah menunggu persetujuan.
//! 2. **Persetujuan**: sebelum AI menjalankan perintah atau mengirim ketikan,
//!    permintaannya masuk antrean ini. UI menampilkannya ke user, yang memilih
//!    izinkan atau tolak. Pemanggil MCP menunggu sampai ada jawaban atau waktu
//!    habis; permintaan yang kedaluwarsa dianggap ditolak.
//!
//! Antrean ada di proses daemon (bukan proses MCP stdio), karena UI dan MCP
//! adalah proses berbeda dan sama-sama berbicara ke daemon lewat IPC.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use uuid::Uuid;

const FILE: &str = "terminal-ai.json";
/// Permintaan menunggu jawaban user paling lama ini (batas atas dari pemanggil).
pub const MAX_WAIT: Duration = Duration::from_secs(120);
/// Antrean penuh = ada yang tidak beres (AI membanjiri); tolak yang baru.
const MAX_PENDING: usize = 20;
/// Teks perintah yang disimpan untuk ditampilkan (karakter).
const MAX_TEXT_CHARS: usize = 20_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// AI tidak boleh memakai terminal sama sekali.
    #[default]
    Off,
    /// AI boleh, tapi tiap perintah butuh persetujuan user di aplikasi.
    Ask,
}

#[derive(Serialize, Deserialize, Default)]
struct Config {
    #[serde(default)]
    mode: Mode,
}

fn path(root: &Path) -> PathBuf {
    root.join(FILE)
}

/// Mode saat ini. File tidak ada, rusak, atau tidak terbaca = `Off`.
pub fn load(root: &Path) -> Mode {
    std::fs::read_to_string(path(root))
        .ok()
        .and_then(|text| serde_json::from_str::<Config>(&text).ok())
        .map(|c| c.mode)
        .unwrap_or_default()
}

pub fn save(root: &Path, mode: Mode) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&Config { mode }).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let target = path(root);
    let tmp = target.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &target).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Menjalankan satu perintah (`terminal_run`).
    Run,
    /// Mengirim ketikan mentah (`terminal_send`).
    Send,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allowed,
    Denied,
    /// User tidak menjawab sebelum waktu habis; diperlakukan sebagai ditolak.
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    pub kind: Kind,
    pub session: String,
    /// Judul tab terminal, untuk ditampilkan.
    pub title: String,
    pub text: String,
    pub created: DateTime<Utc>,
}

struct Entry {
    approval: Approval,
    decision: Option<Decision>,
}

#[derive(Default)]
struct Queue {
    items: Mutex<Vec<Entry>>,
    cv: Condvar,
}

fn queue() -> &'static Queue {
    static QUEUE: OnceLock<Queue> = OnceLock::new();
    QUEUE.get_or_init(Default::default)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Meminta persetujuan user dan menunggu jawabannya (paling lama `wait`).
pub fn request(kind: Kind, session: &str, title: &str, text: &str, wait: Duration) -> Result<Decision, String> {
    let wait = wait.min(MAX_WAIT);
    let q = queue();
    let id = Uuid::new_v4().simple().to_string()[..8].to_string();
    {
        let mut items = lock(&q.items);
        if items.len() >= MAX_PENDING {
            return Err("terlalu banyak permintaan menunggu persetujuan".into());
        }
        items.push(Entry {
            approval: Approval {
                id: id.clone(),
                kind,
                session: session.to_string(),
                title: title.to_string(),
                text: text.chars().take(MAX_TEXT_CHARS).collect(),
                created: Utc::now(),
            },
            decision: None,
        });
    }
    q.cv.notify_all();

    let deadline = Instant::now() + wait;
    let mut items = lock(&q.items);
    let decision = loop {
        let decided = items.iter().find(|e| e.approval.id == id).and_then(|e| e.decision);
        if let Some(d) = decided {
            break d;
        }
        let now = Instant::now();
        if now >= deadline {
            break Decision::Expired;
        }
        items = q.cv.wait_timeout(items, deadline - now).unwrap_or_else(PoisonError::into_inner).0;
    };
    items.retain(|e| e.approval.id != id);
    Ok(decision)
}

/// Permintaan yang masih menunggu jawaban, yang paling lama lebih dulu.
pub fn pending() -> Vec<Approval> {
    let mut all: Vec<Approval> = lock(&queue().items)
        .iter()
        .filter(|e| e.decision.is_none())
        .map(|e| e.approval.clone())
        .collect();
    all.sort_by_key(|a| a.created);
    all
}

/// Jawaban user untuk satu permintaan.
pub fn decide(id: &str, allow: bool) -> Result<(), String> {
    let q = queue();
    let mut items = lock(&q.items);
    let entry = items
        .iter_mut()
        .find(|e| e.approval.id == id && e.decision.is_none())
        .ok_or_else(|| "permintaan sudah selesai atau kedaluwarsa".to_string())?;
    entry.decision = Some(if allow { Decision::Allowed } else { Decision::Denied });
    drop(items);
    q.cv.notify_all();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for_pending(text: &str) -> Approval {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(a) = pending().into_iter().find(|a| a.text == text) {
                return a;
            }
            assert!(Instant::now() < deadline, "permintaan tidak muncul");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn ask(text: &'static str, wait: Duration) -> std::thread::JoinHandle<Result<Decision, String>> {
        std::thread::spawn(move || request(Kind::Run, "s1", "bash", text, wait))
    }

    #[test]
    fn mode_bawaan_mati_dan_file_rusak_tetap_mati() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load(tmp.path()), Mode::Off);
        save(tmp.path(), Mode::Ask).unwrap();
        assert_eq!(load(tmp.path()), Mode::Ask);
        save(tmp.path(), Mode::Off).unwrap();
        assert_eq!(load(tmp.path()), Mode::Off);
        std::fs::write(tmp.path().join(FILE), "{ rusak").unwrap();
        assert_eq!(load(tmp.path()), Mode::Off);
        std::fs::write(tmp.path().join(FILE), r#"{"mode":"entah"}"#).unwrap();
        assert_eq!(load(tmp.path()), Mode::Off);
    }

    #[test]
    fn izinkan_dan_tolak_sampai_ke_penanya() {
        let t = ask("uji-izinkan", Duration::from_secs(10));
        let a = wait_for_pending("uji-izinkan");
        assert_eq!((a.kind, a.session.as_str(), a.title.as_str()), (Kind::Run, "s1", "bash"));
        decide(&a.id, true).unwrap();
        assert_eq!(t.join().unwrap().unwrap(), Decision::Allowed);

        let t = ask("uji-tolak", Duration::from_secs(10));
        let a = wait_for_pending("uji-tolak");
        decide(&a.id, false).unwrap();
        assert_eq!(t.join().unwrap().unwrap(), Decision::Denied);
        assert!(pending().iter().all(|a| a.text != "uji-izinkan" && a.text != "uji-tolak"));
    }

    #[test]
    fn tanpa_jawaban_kedaluwarsa_dan_tidak_bisa_dijawab_lagi() {
        let t = ask("uji-kedaluwarsa", Duration::from_millis(150));
        let a = wait_for_pending("uji-kedaluwarsa");
        assert_eq!(t.join().unwrap().unwrap(), Decision::Expired);
        assert!(decide(&a.id, true).is_err(), "jawaban untuk permintaan yang sudah lewat harus ditolak");
        assert!(decide("tidak-ada", true).is_err());
    }

    #[test]
    fn jawaban_pertama_menang() {
        let t = ask("uji-dua-kali", Duration::from_secs(10));
        let a = wait_for_pending("uji-dua-kali");
        decide(&a.id, false).unwrap();
        // Setelah ditolak, "izinkan" susulan tidak boleh mengubah hasil.
        let second = decide(&a.id, true);
        assert_eq!(t.join().unwrap().unwrap(), Decision::Denied);
        assert!(second.is_err());
    }
}
