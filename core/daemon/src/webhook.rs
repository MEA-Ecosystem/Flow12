//! Pemicu webhook: server HTTP (lihat `mcp_http`) menaruh permintaan yang sah
//! ke antrean di sini, lalu penjadwal mengambilnya dan menjalankan workflow.
//!
//! Selalu butuh kunci: tidak ada webhook tanpa `secret_var`. Kunci dibaca dari
//! variable di daemon, dibandingkan constant-time, dan tidak pernah dikirim
//! ke UI, log, atau AI.

use crate::model::NodeKind;
use crate::storage::WorkflowStore;
use crate::variables::VariableStore;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;

/// Permintaan menunggu per jalur; selebihnya ditolak (429).
const MAX_QUEUED: usize = 20;
pub const MAX_PATH: usize = 40;

static QUEUE: Mutex<Option<HashMap<String, VecDeque<String>>>> = Mutex::new(None);

/// Huruf kecil, angka, `-`, `_`; 1 sampai 40 karakter.
pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH
        && path
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Mengambil satu permintaan yang menunggu untuk jalur ini.
pub fn take(path: &str) -> Option<String> {
    let mut guard = QUEUE.lock().unwrap_or_else(|p| p.into_inner());
    guard.as_mut()?.get_mut(path)?.pop_front()
}

fn push(path: &str, body: String) -> bool {
    let mut guard = QUEUE.lock().unwrap_or_else(|p| p.into_inner());
    let queue = guard.get_or_insert_with(HashMap::new).entry(path.to_string()).or_default();
    if queue.len() >= MAX_QUEUED {
        return false;
    }
    queue.push_back(body);
    true
}

/// Memeriksa kunci lalu mengantre. Mengembalikan kode HTTP: 202 diterima,
/// 401 untuk jalur yang tidak ada ATAU kunci salah (sengaja sama, supaya
/// jalur tidak bisa ditebak), 429 antrean penuh.
pub fn accept(root: &Path, path: &str, key: &str, body: &[u8]) -> u16 {
    if !valid_path(path) || key.is_empty() {
        return 401;
    }
    let Ok(workflows) = WorkflowStore::new(root).load_all() else {
        return 401;
    };
    let vars = VariableStore::new(root);
    let found = workflows.iter().filter(|w| w.enabled).find_map(|w| match &w.nodes.get(&w.entry_node)?.kind {
        NodeKind::TriggerWebhook { path: p, secret_var } if p == path => Some(secret_var.clone()),
        _ => None,
    });
    let Some(secret_var) = found else { return 401 };
    let Ok(secret) = vars.resolve(&secret_var) else { return 401 };
    if secret.is_empty() || !ct_eq(key.as_bytes(), secret.as_bytes()) {
        return 401;
    }
    let text = String::from_utf8_lossy(body).into_owned();
    if push(path, text) {
        202
    } else {
        429
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jalur_valid_hanya_huruf_kecil_angka_strip() {
        assert!(valid_path("deploy-1_a"));
        for bad in ["", "A", "a/b", "a b", "../x", &"a".repeat(41)] {
            assert!(!valid_path(bad), "{bad}");
        }
    }

    #[test]
    fn antrean_berurutan_dan_dibatasi() {
        for i in 0..MAX_QUEUED {
            assert!(push("uji-antre", i.to_string()));
        }
        assert!(!push("uji-antre", "lebih".into()));
        assert_eq!(take("uji-antre").as_deref(), Some("0"));
        assert!(push("uji-antre", "baru".into()));
        while take("uji-antre").is_some() {}
        assert_eq!(take("uji-antre"), None);
    }
}
