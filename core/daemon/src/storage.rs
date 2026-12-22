//! Layer storage: baca/tulis definisi [`Workflow`] ke/dari disk.
//!
//! Lokasi penyimpanan mengikuti `docs/file-conventions.md`:
//! `<data_dir>/workflows/<uuid>.json`, satu file per workflow.
//! `<data_dir>` sendiri resolve ke lokasi data aplikasi standar OS
//! (lihat [`data_dir`]).

use crate::model::Workflow;
use std::collections::{HashMap, HashSet};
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

    /// Ditolak karena isinya melanggar aturan antar-workflow (putaran, atau
    /// masih dipakai workflow lain). Pesannya sudah siap dibaca user.
    #[error("{0}")]
    Invalid(String),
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

const MAX_BACKUPS: usize = 20;

/// Tulis ke file sementara lalu `rename`, supaya crash di tengah jalan tidak
/// menyisakan file setengah jadi.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let result = std::fs::File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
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

        // Gagal mencadangkan tidak boleh menghalangi simpan.
        if let Err(e) = self.backup(workflow.id, Some(workflow)) {
            tracing::warn!(error = %e, "gagal mencadangkan workflow");
        }

        write_atomic(&path, json.as_bytes()).map_err(|source| StorageError::Write {
            path: path.clone(),
            source,
        })
    }

    /// Menyalin isi lama ke `<data_dir>/backups/<id>/<waktu>.json` sebelum
    /// ditimpa atau dihapus; hanya [`MAX_BACKUPS`] terbaru yang disimpan.
    /// Dilewati kalau `new` sama dengan isi lama selain `updated_at`.
    fn backup(&self, id: Uuid, new: Option<&Workflow>) -> std::io::Result<()> {
        let old = match std::fs::read(workflow_file_path(&self.root, id)) {
            Ok(old) => old,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if let (Some(new), Ok(mut before)) = (new, serde_json::from_slice::<Workflow>(&old)) {
            before.updated_at = new.updated_at;
            if serde_json::to_value(&before).ok() == serde_json::to_value(new).ok() {
                return Ok(());
            }
        }
        let dir = self.root.join("backups").join(id.to_string());
        std::fs::create_dir_all(&dir)?;
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ");
        write_atomic(&dir.join(format!("{stamp}.json")), &old)?;

        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        for extra in &files[..files.len().saturating_sub(MAX_BACKUPS)] {
            std::fs::remove_file(extra)?;
        }
        Ok(())
    }

    /// Simpanan dari user di aplikasi. Menandai workflow aktif berarti user sudah
    /// memeriksanya, jadi tanda `pending_review` dihapus. Selama masih nonaktif,
    /// tanda dari simpanan sebelumnya dipertahankan; tanda kiriman UI diabaikan.
    pub fn save_for_user(&self, workflow: &mut Workflow) -> Result<(), StorageError> {
        self.check_sub_workflows(workflow)?;
        workflow.pending_review = !workflow.enabled
            && self.load(workflow.id).map(|before| before.pending_review).unwrap_or(false);
        self.save(workflow)
    }

    /// Simpanan dari AI (MCP): selalu nonaktif dan menunggu pemeriksaan user,
    /// bahkan untuk workflow yang tadinya aktif.
    pub fn save_for_ai(&self, workflow: &mut Workflow) -> Result<(), StorageError> {
        self.check_sub_workflows(workflow)?;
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

    /// Workflow lain (ID dan nama) yang memanggil `id` lewat node SubWorkflow.
    pub fn used_by(&self, id: Uuid) -> Result<Vec<(Uuid, String)>, StorageError> {
        let mut users: Vec<(Uuid, String)> = self
            .load_all()?
            .into_iter()
            .filter(|w| w.id != id && w.sub_workflow_ids().contains(&id))
            .map(|w| (w.id, w.name))
            .collect();
        users.sort_by(|a, b| a.1.cmp(&b.1));
        Ok(users)
    }

    /// Seperti [`delete`](Self::delete), tapi menolak kalau workflow ini masih
    /// dipakai sebagai anak oleh workflow lain (node mereka akan rusak).
    pub fn delete_checked(&self, id: Uuid) -> Result<(), StorageError> {
        let users = self.used_by(id)?;
        if !users.is_empty() {
            let names: Vec<&str> = users.iter().map(|(_, name)| name.as_str()).collect();
            return Err(StorageError::Invalid(format!(
                "workflow ini masih dipakai oleh: {}. Lepas dulu node-nya di sana, baru hapus.",
                names.join(", ")
            )));
        }
        self.delete(id)
    }

    /// Menolak workflow yang membuat putaran antar-workflow (A memanggil B,
    /// B memanggil A, atau memanggil dirinya sendiri). `workflow` diperiksa
    /// dengan isinya yang baru, bukan yang ada di disk.
    ///
    /// Anak yang tidak ada di disk tidak ditolak di sini (mis. hasil impor);
    /// itu baru gagal saat dijalankan, dengan pesan yang jelas.
    fn check_sub_workflows(&self, workflow: &Workflow) -> Result<(), StorageError> {
        let direct = workflow.sub_workflow_ids();
        if direct.is_empty() {
            return Ok(());
        }
        let mut graph: HashMap<Uuid, (String, Vec<Uuid>)> = self
            .load_all()?
            .into_iter()
            .map(|w| (w.id, (w.name.clone(), w.sub_workflow_ids())))
            .collect();
        graph.insert(workflow.id, (workflow.name.clone(), direct.clone()));

        // Cari jalan dari tiap anak kembali ke `workflow` itu sendiri.
        let mut seen = HashSet::new();
        for child in direct {
            let mut trail = vec![workflow.id];
            if find_way_back(&graph, child, workflow.id, &mut trail, &mut seen) {
                let names: Vec<&str> = trail
                    .iter()
                    .map(|id| graph.get(id).map_or("?", |(name, _)| name.as_str()))
                    .collect();
                return Err(StorageError::Invalid(format!(
                    "workflow tidak boleh memanggil dirinya sendiri, langsung atau lewat workflow lain: {}",
                    names.join(" → ")
                )));
            }
        }
        Ok(())
    }

    /// Menghapus workflow dari disk berdasarkan ID.
    pub fn delete(&self, id: Uuid) -> Result<(), StorageError> {
        let path = workflow_file_path(&self.root, id);
        if let Err(e) = self.backup(id, None) {
            tracing::warn!(error = %e, "gagal mencadangkan workflow");
        }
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

/// Apakah dari `at` ada jalan lewat node SubWorkflow sampai ke `target`?
/// `trail` diisi jalannya (dari `target` sampai `target` lagi) kalau ketemu.
fn find_way_back(
    graph: &HashMap<Uuid, (String, Vec<Uuid>)>,
    at: Uuid,
    target: Uuid,
    trail: &mut Vec<Uuid>,
    seen: &mut HashSet<Uuid>,
) -> bool {
    trail.push(at);
    if at == target {
        return true;
    }
    if seen.insert(at) {
        if let Some((_, children)) = graph.get(&at) {
            for child in children {
                if find_way_back(graph, *child, target, trail, seen) {
                    return true;
                }
            }
        }
    }
    trail.pop();
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{NodeKind, Workflow};

    #[test]
    fn isi_lama_dicadangkan_saat_berubah_dan_dihapus() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());
        let mut wf = Workflow::new_empty("satu");
        let dir = tmp.path().join("backups").join(wf.id.to_string());
        let jumlah = || std::fs::read_dir(&dir).map_or(0, |d| d.count());

        store.save(&mut wf).unwrap();
        store.save(&mut wf).unwrap();
        assert_eq!(jumlah(), 0, "isi sama tidak dicadangkan");
        wf.name = "dua".into();
        store.save(&mut wf).unwrap();
        assert_eq!(jumlah(), 1);
        store.delete(wf.id).unwrap();
        assert_eq!(jumlah(), 2);
        assert_eq!(std::fs::read_dir(tmp.path().join("workflows")).unwrap().count(), 0);
    }

    /// Menambah satu node SubWorkflow di ujung rantai `wf`.
    fn tambah_panggilan(wf: &mut Workflow, anak: Uuid) {
        let mut tail = wf.entry_node.clone();
        while let Some(next) = wf.nodes[&tail].next.clone() {
            tail = next;
        }
        let id = Uuid::new_v4().to_string();
        wf.nodes.get_mut(&tail).unwrap().next = Some(id.clone());
        wf.nodes.insert(
            id.clone(),
            crate::model::Node {
                id,
                label: "panggil".into(),
                kind: NodeKind::SubWorkflow { workflow_id: anak },
                next: None,
                position: crate::model::NodePosition { x: 0.0, y: 0.0 },
                run: Default::default(),
            },
        );
    }

    /// Workflow bernama `nama` yang memanggil semua `anak` berurutan.
    fn memanggil(nama: &str, anak: &[Uuid]) -> Workflow {
        let mut wf = Workflow::new_empty(nama);
        for child in anak {
            tambah_panggilan(&mut wf, *child);
        }
        wf
    }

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
    fn menyimpan_workflow_yang_memanggil_dirinya_sendiri_ditolak() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());
        let mut wf = memanggil("Diri", &[]);
        let sendiri = wf.id;
        tambah_panggilan(&mut wf, sendiri);
        let err = store.save_for_user(&mut wf).unwrap_err();
        assert!(matches!(err, StorageError::Invalid(_)), "{err}");
        assert!(err.to_string().contains("Diri → Diri"), "{err}");
    }

    #[test]
    fn putaran_antar_workflow_ditolak_dan_menyebut_jalurnya() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());

        // C dipanggil B, B dipanggil A. Menyambung C ke A menutup putaran.
        let mut c = memanggil("C", &[]);
        let mut b = memanggil("B", &[c.id]);
        let mut a = memanggil("A", &[b.id]);
        store.save_for_user(&mut c).unwrap();
        store.save_for_user(&mut b).unwrap();
        store.save_for_user(&mut a).unwrap();

        let mut c_baru = memanggil("C", &[a.id]);
        c_baru.id = c.id;
        let err = store.save_for_user(&mut c_baru).unwrap_err();
        assert!(matches!(err, StorageError::Invalid(_)));
        assert!(err.to_string().contains("C → A → B → C"), "{err}");
        // Yang di disk tetap versi lama.
        assert!(store.load(c.id).unwrap().sub_workflow_ids().is_empty());
    }

    #[test]
    fn rantai_tanpa_putaran_boleh_disimpan() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());
        let mut c = memanggil("C", &[]);
        let mut b = memanggil("B", &[c.id]);
        // A memanggil B dan C sekaligus (berlian, bukan putaran).
        let mut a = memanggil("A", &[b.id, c.id]);
        for wf in [&mut c, &mut b, &mut a] {
            store.save_for_user(wf).unwrap();
        }
        assert_eq!(store.load(a.id).unwrap().sub_workflow_ids().len(), 2);
    }

    #[test]
    fn anak_yang_tidak_ada_di_disk_tidak_menghalangi_penyimpanan() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());
        let mut wf = memanggil("Hasil impor", &[Uuid::new_v4()]);
        store.save_for_user(&mut wf).unwrap();
    }

    #[test]
    fn simpanan_ai_juga_memeriksa_putaran() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());
        let mut wf = memanggil("Diri", &[]);
        let sendiri = wf.id;
        tambah_panggilan(&mut wf, sendiri);
        assert!(matches!(store.save_for_ai(&mut wf), Err(StorageError::Invalid(_))));
    }

    #[test]
    fn used_by_dan_delete_checked_melindungi_anak_yang_dipakai() {
        let tmp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::new(tmp.path());
        let mut anak = memanggil("Anak", &[]);
        let mut induk = memanggil("Induk", &[anak.id]);
        store.save_for_user(&mut anak).unwrap();
        store.save_for_user(&mut induk).unwrap();

        assert_eq!(store.used_by(anak.id).unwrap(), vec![(induk.id, "Induk".to_string())]);
        let err = store.delete_checked(anak.id).unwrap_err();
        assert!(err.to_string().contains("Induk"), "{err}");
        assert!(store.load(anak.id).is_ok());

        // Induk boleh dihapus, lalu anak bebas.
        store.delete_checked(induk.id).unwrap();
        store.delete_checked(anak.id).unwrap();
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
