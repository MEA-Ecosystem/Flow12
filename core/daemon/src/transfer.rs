//! Impor dan ekspor workflow sebagai file JSON, untuk dibagikan atau dicadangkan.
//!
//! Format file sama dengan file di folder `workflows/`.

use crate::model::Workflow;
use crate::storage::WorkflowStore;
use chrono::Utc;
use std::path::Path;
use uuid::Uuid;

/// Batas ukuran file impor, supaya file asal-asalan tidak memenuhi memori.
const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// Menyalin workflow `id` ke `path`.
pub fn export(store: &WorkflowStore, id: Uuid, path: &Path) -> Result<(), String> {
    let workflow = store.load(id).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&workflow).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("gagal menulis {}: {e}", path.display()))
}

/// Menyimpan isi file sebagai workflow baru dengan ID baru, sehingga tidak
/// pernah menimpa workflow yang ada.
///
/// Hasil impor selalu **nonaktif**: workflow dari orang lain bisa berisi
/// perintah program atau jadwal, jadi harus diperiksa dan diaktifkan sendiri.
pub fn import(store: &WorkflowStore, path: &Path) -> Result<Workflow, String> {
    let fail = |e: &dyn std::fmt::Display| format!("gagal membaca {}: {e}", path.display());
    let size = std::fs::metadata(path).map_err(|e| fail(&e))?.len();
    if size > MAX_BYTES {
        return Err("file terlalu besar untuk sebuah workflow".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| fail(&e))?;
    let mut workflow: Workflow =
        serde_json::from_str(&text).map_err(|e| format!("bukan file workflow Flow12 yang valid: {e}"))?;
    workflow.validate().map_err(|e| e.to_string())?;

    workflow.id = Uuid::new_v4();
    workflow.enabled = false;
    workflow.pending_review = true;
    workflow.created_at = Utc::now();
    store.save(&mut workflow).map_err(|e| e.to_string())?;
    Ok(workflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, WorkflowStore) {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());
        (tmp, store)
    }

    #[test]
    fn ekspor_lalu_impor_menjadi_workflow_baru_yang_nonaktif() {
        let (tmp, store) = store();
        let mut asli = Workflow::new_empty("Contoh");
        store.save(&mut asli).unwrap();

        let file = tmp.path().join("contoh.json");
        export(&store, asli.id, &file).unwrap();
        let baru = import(&store, &file).unwrap();

        assert_ne!(baru.id, asli.id);
        assert!(!baru.enabled);
        assert!(baru.pending_review, "hasil impor menunggu pemeriksaan user");
        assert_eq!(baru.name, "Contoh");
        assert_eq!(baru.nodes.len(), asli.nodes.len());
        assert_eq!(store.load_all().unwrap().len(), 2);
    }

    #[test]
    fn impor_menolak_file_rusak_dan_alur_berputar() {
        let (tmp, store) = store();
        let rusak = tmp.path().join("rusak.json");
        std::fs::write(&rusak, "{ bukan json").unwrap();
        assert!(import(&store, &rusak).is_err());

        let mut wf = Workflow::new_empty("Putar");
        let entry = wf.entry_node.clone();
        wf.nodes.get_mut(&entry).unwrap().next = Some(entry.clone());
        let putar = tmp.path().join("putar.json");
        std::fs::write(&putar, serde_json::to_string(&wf).unwrap()).unwrap();
        assert!(import(&store, &putar).is_err());
        assert!(store.load_all().unwrap().is_empty());
    }
}
