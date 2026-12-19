//! Layer storage: baca/tulis definisi [`Workflow`] ke/dari disk.
//!
//! Lokasi penyimpanan mengikuti `docs/file-conventions.md`:
//! `<data_dir>/workflows/<uuid>.json`, satu file per workflow.
//! `<data_dir>` sendiri resolve ke lokasi data aplikasi standar OS
//! (lihat [`data_dir`]).

use crate::model::Workflow;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("gagal membaca file workflow di {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("gagal menulis file workflow di {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("gagal parse JSON workflow di {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("workflow dengan id {0} tidak ditemukan")]
    NotFound(Uuid),

    #[error("gagal menentukan direktori data aplikasi (OS tidak dikenali)")]
    NoDataDir,
}

/// Resolve direktori data aplikasi Flow12 sesuai OS, mengikuti
/// `docs/file-conventions.md`:
/// - Linux   -> ~/.local/share/flow12/
/// - macOS   -> ~/Library/Application Support/flow12/
/// - Windows -> %APPDATA%\flow12\
pub fn data_dir() -> Result<PathBuf, StorageError> {
    directories::ProjectDirs::from("", "", "flow12")
        .map(|dirs| dirs.data_dir().to_path_buf())
        .ok_or(StorageError::NoDataDir)
}

fn workflows_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("workflows")
}

fn workflow_file_path(data_dir: &Path, id: Uuid) -> PathBuf {
    workflows_dir(data_dir).join(format!("{id}.json"))
}

/// Repository sederhana untuk operasi CRUD workflow di disk.
///
/// Diparameterisasi dengan `root` (bukan selalu [`data_dir`] asli)
/// supaya mudah dites dengan direktori temporary.
pub struct WorkflowStore {
    root: PathBuf,
}

impl WorkflowStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Membuat [`WorkflowStore`] yang menunjuk ke lokasi data aplikasi
    /// standar OS (lihat [`data_dir`]).
    pub fn from_default_location() -> Result<Self, StorageError> {
        Ok(Self::new(data_dir()?))
    }

    fn ensure_workflows_dir(&self) -> Result<PathBuf, StorageError> {
        let dir = workflows_dir(&self.root);
        std::fs::create_dir_all(&dir).map_err(|source| StorageError::Write {
            path: dir.clone(),
            source,
        })?;
        Ok(dir)
    }

    /// Menyimpan workflow (membuat baru atau menimpa yang sudah ada).
    /// `updated_at` akan diisi otomatis ke waktu sekarang.
    pub fn save(&self, workflow: &mut Workflow) -> Result<(), StorageError> {
        self.ensure_workflows_dir()?;
        workflow.updated_at = chrono::Utc::now();

        let path = workflow_file_path(&self.root, workflow.id);
        let json = serde_json::to_string_pretty(workflow).map_err(|source| StorageError::Parse {
            path: path.clone(),
            source,
        })?;

        std::fs::write(&path, json).map_err(|source| StorageError::Write {
            path: path.clone(),
            source,
        })
    }

    /// Simpanan dari user di aplikasi. Menandai workflow aktif berarti user sudah
    /// memeriksanya, jadi tanda `pending_review` dihapus. Selama masih nonaktif,
    /// tanda dari simpanan sebelumnya dipertahankan; tanda kiriman UI diabaikan.
    pub fn save_for_user(&self, workflow: &mut Workflow) -> Result<(), StorageError> {
        workflow.pending_review = !workflow.enabled
            && self.load(workflow.id).map(|before| before.pending_review).unwrap_or(false);
        self.save(workflow)
    }

    /// Simpanan dari AI (MCP): selalu nonaktif dan menunggu pemeriksaan user,
    /// bahkan untuk workflow yang tadinya aktif.
    pub fn save_for_ai(&self, workflow: &mut Workflow) -> Result<(), StorageError> {
        workflow.enabled = false;
        workflow.pending_review = true;
        self.save(workflow)
    }

    /// Membaca satu workflow berdasarkan ID.
    pub fn load(&self, id: Uuid) -> Result<Workflow, StorageError> {
        let path = workflow_file_path(&self.root, id);

        let content = std::fs::read_to_string(&path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                StorageError::NotFound(id)
            } else {
                StorageError::Read {
                    path: path.clone(),
                    source,
                }
            }
        })?;

        serde_json::from_str(&content).map_err(|source| StorageError::Parse { path, source })
    }

    /// Membaca seluruh workflow yang tersimpan di disk.
    ///
    /// File yang gagal di-parse akan dilewati (bukan menghentikan
    /// keseluruhan proses) — daemon tetap bisa jalan dengan workflow
    /// lain yang valid, sambil error spesifik dicatat lewat `tracing`.
    pub fn load_all(&self) -> Result<Vec<Workflow>, StorageError> {
        let dir = self.ensure_workflows_dir()?;
        let mut result = Vec::new();

        for entry in std::fs::read_dir(&dir).map_err(|source| StorageError::Read {
            path: dir.clone(),
            source,
        })? {
            let entry = entry.map_err(|source| StorageError::Read {
                path: dir.clone(),
                source,
            })?;
            let path = entry.path();

            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }

            match std::fs::read_to_string(&path) {
                Ok(content) => match serde_json::from_str::<Workflow>(&content) {
                    Ok(wf) => result.push(wf),
                    Err(e) => {
                        tracing::warn!(path = %path.display(), error = %e, "melewati file workflow yang gagal di-parse");
                    }
                },
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "gagal membaca file workflow");
                }
            }
        }

        Ok(result)
    }

    /// Menghapus workflow dari disk berdasarkan ID.
    pub fn delete(&self, id: Uuid) -> Result<(), StorageError> {
        let path = workflow_file_path(&self.root, id);
        std::fs::remove_file(&path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                StorageError::NotFound(id)
            } else {
                StorageError::Write {
                    path: path.clone(),
                    source,
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Workflow;

    #[test]
    fn simpan_lalu_baca_kembali_workflow() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());

        let mut wf = Workflow::new_empty("Tes Simpan");
        let id = wf.id;

        store.save(&mut wf).unwrap();
        let loaded = store.load(id).unwrap();

        assert_eq!(loaded.id, id);
        assert_eq!(loaded.name, "Tes Simpan");
    }

    #[test]
    fn load_workflow_yang_tidak_ada_mengembalikan_not_found() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());

        let result = store.load(Uuid::new_v4());
        assert!(matches!(result, Err(StorageError::NotFound(_))));
    }

    #[test]
    fn load_all_mengembalikan_semua_workflow_tersimpan() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());

        let mut wf1 = Workflow::new_empty("Satu");
        let mut wf2 = Workflow::new_empty("Dua");
        store.save(&mut wf1).unwrap();
        store.save(&mut wf2).unwrap();

        let all = store.load_all().unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn load_all_melewati_file_rusak_tanpa_gagal_total() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());

        let mut wf = Workflow::new_empty("Valid");
        store.save(&mut wf).unwrap();

        // Tulis file JSON rusak secara manual di folder yang sama.
        let bad_path = workflows_dir(tmp.path()).join("rusak.json");
        std::fs::write(&bad_path, "{ bukan json valid").unwrap();

        let all = store.load_all().unwrap();
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn delete_menghapus_workflow_dari_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());

        let mut wf = Workflow::new_empty("Akan Dihapus");
        let id = wf.id;
        store.save(&mut wf).unwrap();

        store.delete(id).unwrap();
        assert!(matches!(store.load(id), Err(StorageError::NotFound(_))));
    }
}
