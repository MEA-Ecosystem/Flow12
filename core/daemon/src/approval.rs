//! Persetujuan user untuk node `Approval`. Workflow menunggu di prosesnya sendiri
//! dan bertukar file di `<data_dir>/approvals/`, sehingga aplikasi atau CLI bisa
//! menjawab dari proses lain. Sengaja tidak ada alat MCP untuk menyetujui.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Permintaan yang tidak diperbarui selama ini dianggap ditinggalkan prosesnya.
const STALE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pending {
    pub id: Uuid,
    pub message: String,
}

fn dir(root: &Path) -> PathBuf {
    root.join("approvals")
}

pub fn pending(root: &Path) -> Vec<Pending> {
    let fresh = |path: &Path| {
        path.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().map_or(true, |age| age < STALE))
    };
    std::fs::read_dir(dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json") && fresh(path))
        .filter_map(|path| serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok())
        .collect()
}

pub fn decide(root: &Path, id: Uuid, approve: bool) -> Result<(), String> {
    if !pending(root).iter().any(|p| p.id == id) {
        return Err("permintaan itu sudah tidak menunggu".into());
    }
    std::fs::write(dir(root).join(format!("{id}.jawab")), if approve { "ya" } else { "tidak" }).map_err(|e| e.to_string())
}

/// Menunggu jawaban. Ditolak atau habis waktu = galat, sehingga alur berhenti.
pub fn wait(root: &Path, message: &str, minutes: u64) -> Result<(), String> {
    let request = Pending { id: Uuid::new_v4(), message: message.to_string() };
    let text = serde_json::to_string(&request).map_err(|e| e.to_string())?;
    let file = dir(root).join(format!("{}.json", request.id));
    let answer = file.with_extension("jawab");
    std::fs::create_dir_all(dir(root)).map_err(|e| e.to_string())?;
    // Gagal menampilkan notifikasi (mis. server) tidak menggagalkan node.
    const TITLE: &str = "Flow12 menunggu persetujuan";
    let mut buttons = crate::notify::ask(TITLE, message);
    if buttons.is_none() {
        let _ = crate::notify::send(TITLE, message);
    }

    let limit = Duration::from_secs(minutes.clamp(1, 1440) * 60);
    let start = Instant::now();
    let result = loop {
        // Ditulis ulang sebagai tanda masih menunggu.
        std::fs::write(&file, &text).map_err(|e| e.to_string())?;
        match std::fs::read_to_string(&answer).as_deref() {
            Ok("ya") => break Ok(()),
            Ok("tidak") => break Err("ditolak user".to_string()),
            _ => {}
        }
        if let Some(status) = buttons.as_mut().and_then(|child| child.try_wait().ok().flatten()) {
            let mut choice = String::new();
            if let Some(mut out) = buttons.take().and_then(|child| child.stdout) {
                let _ = std::io::Read::read_to_string(&mut out, &mut choice);
            }
            match choice.trim() {
                "approve" => break Ok(()),
                "reject" => break Err("ditolak user".to_string()),
                // notify-send lama tidak mengenal tombol: kirim notifikasi biasa.
                _ if !status.success() => {
                    let _ = crate::notify::send(TITLE, message);
                }
                // Ditutup tanpa memilih: tetap menunggu jawaban dari aplikasi.
                _ => {}
            }
        }
        if start.elapsed() > limit {
            break Err("tidak ada persetujuan sampai batas waktu".to_string());
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    if let Some(mut child) = buttons {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_file(&answer);
    result
}
