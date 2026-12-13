//! Model data inti Flow12: `Workflow` dan `Node`.
//!
//! Satu [`Workflow`] adalah satu graph yang terdiri dari beberapa [`Node`]
//! yang saling terhubung lewat `next` (untuk alur normal) atau cabang
//! `on_true` / `on_false` (khusus node [`NodeKind::Condition`]).
//!
//! Setiap workflow punya tepat satu node trigger (ditandai lewat
//! [`NodeKind`] varian trigger: `Manual`, `Schedule`, `FileWatch`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// Identitas unik sebuah node di dalam satu workflow.
pub type NodeId = String;

/// Satu workflow lengkap — unit yang disimpan sebagai satu file JSON lokal.
///
/// Lihat `docs/file-conventions.md` di root repo untuk lokasi penyimpanan
/// file workflow di disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workflow {
    /// ID unik, stabil sepanjang umur workflow (tidak berubah walau di-rename).
    pub id: Uuid,

    /// Nama yang ditampilkan di UI, boleh diubah user kapan saja.
    pub name: String,

    /// Status aktif/nonaktif. Workflow nonaktif tidak dijadwalkan/dipantau
    /// oleh scheduler, tapi tetap bisa dijalankan manual lewat UI.
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Seluruh node dalam workflow ini, key = [`NodeId`].
    pub nodes: HashMap<NodeId, Node>,

    /// ID node yang menjadi titik awal eksekusi (node trigger).
    pub entry_node: NodeId,

    /// Kapan workflow ini pertama dibuat.
    pub created_at: chrono::DateTime<chrono::Utc>,

    /// Kapan definisi workflow ini terakhir diubah.
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

fn default_true() -> bool {
    true
}

impl Workflow {
    /// Membuat workflow baru kosong, hanya berisi satu node trigger Manual.
    pub fn new_empty(name: impl Into<String>) -> Self {
        let now = chrono::Utc::now();
        let entry_id = Uuid::new_v4().to_string();

        let mut nodes = HashMap::new();
        nodes.insert(
            entry_id.clone(),
            Node {
                id: entry_id.clone(),
                label: "Manual Trigger".to_string(),
                kind: NodeKind::TriggerManual,
                next: None,
                position: NodePosition { x: 0.0, y: 0.0 },
                run: Default::default(),
            },
        );

        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            enabled: true,
            nodes,
            entry_node: entry_id,
            created_at: now,
            updated_at: now,
        }
    }

    /// Validasi struktural dasar: entry_node harus ada, dan setiap
    /// referensi `next`/`on_true`/`on_false` harus menunjuk ke node
    /// yang benar-benar ada di `nodes`.
    pub fn validate(&self) -> Result<(), ValidationError> {
        if !self.nodes.contains_key(&self.entry_node) {
            return Err(ValidationError::MissingEntryNode(self.entry_node.clone()));
        }

        for (id, node) in &self.nodes {
            for target in node.referenced_next_ids() {
                if !self.nodes.contains_key(&target) {
                    return Err(ValidationError::DanglingReference {
                        from: id.clone(),
                        to: target,
                    });
                }
            }
        }

        self.check_cycles()
    }

    /// Menolak alur yang berputar: node dibuang satu per satu mulai dari
    /// yang tidak punya panah masuk; sisanya pasti bagian dari putaran.
    fn check_cycles(&self) -> Result<(), ValidationError> {
        let mut incoming: HashMap<&NodeId, usize> = self.nodes.keys().map(|id| (id, 0)).collect();
        for node in self.nodes.values() {
            for target in node.referenced_next_ids() {
                if let Some(count) = incoming.get_mut(&target) {
                    *count += 1;
                }
            }
        }

        let mut ready: Vec<&NodeId> = incoming
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(id, _)| *id)
            .collect();
        while let Some(id) = ready.pop() {
            incoming.remove(id);
            for target in self.nodes[id].referenced_next_ids() {
                if let Some(count) = incoming.get_mut(&target) {
                    *count -= 1;
                    if *count == 0 {
                        ready.extend(self.nodes.get_key_value(&target).map(|(k, _)| k));
                    }
                }
            }
        }

        match incoming.keys().min() {
            Some(id) => Err(ValidationError::Cycle((*id).clone())),
            None => Ok(()),
        }
    }
}

/// Error validasi struktural workflow.
#[derive(Debug, thiserror::Error)]
pub enum ValidationError {
    #[error("entry_node '{0}' tidak ditemukan di dalam daftar nodes")]
    MissingEntryNode(NodeId),

    #[error("node '{from}' mereferensikan node '{to}' yang tidak ada")]
    DanglingReference { from: NodeId, to: NodeId },

    #[error("alur berputar tanpa henti, melibatkan node '{0}'")]
    Cycle(NodeId),
}

/// Posisi visual node di kanvas UI. Tidak memengaruhi eksekusi,
/// murni untuk keperluan tampilan di `apps/desktop`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct NodePosition {
    pub x: f64,
    pub y: f64,
}

/// Satu node di dalam workflow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,

    /// Nama tampilan, boleh diubah bebas oleh user (beda dari `id`).
    pub label: String,

    pub kind: NodeKind,

    /// Node berikutnya dalam alur normal (non-percabangan).
    /// Node `Condition` tidak memakai field ini — ia memakai
    /// `on_true`/`on_false` yang ada di dalam `NodeKind::Condition`.
    pub next: Option<NodeId>,

    pub position: NodePosition,

    #[serde(flatten)]

    pub run: RunOptions,
}

impl Node {
    /// Semua NodeId yang direferensikan node ini sebagai tujuan alur
    /// berikutnya — dipakai untuk validasi struktural.
    fn referenced_next_ids(&self) -> Vec<NodeId> {
        let mut ids = Vec::new();
        if let Some(n) = &self.next {
            ids.push(n.clone());
        }
        if let NodeKind::Condition {
            on_true, on_false, ..
        } = &self.kind
        {
            if let Some(t) = on_true {
                ids.push(t.clone());
            }
            if let Some(f) = on_false {
                ids.push(f.clone());
            }
        }
        ids
    }
}

/// Batas waktu dan coba ulang per node.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunOptions {
    /// Hanya untuk Shell Command. Kosong = tanpa batas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// Jumlah percobaan ulang setelah gagal (maksimal 10).
    #[serde(default)]
    pub retries: u8,
}

/// Seluruh jenis node yang didukung Flow12 v1.
///
/// Dikelompokkan menjadi tiga kategori sesuai `docs/node-reference.md`:
/// Trigger, Action, dan Logic.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum NodeKind {
    // ---- Trigger ----
    /// Workflow hanya berjalan ketika user menekan "Run" di UI.
    TriggerManual,

    /// Workflow berjalan otomatis sesuai jadwal cron.
    TriggerSchedule {
        /// Ekspresi cron standar 5 kolom (menit jam tanggal bulan hari).
        cron_expr: String,
    },

    /// Workflow berjalan ketika ada perubahan file di folder yang dipantau.
    TriggerFileWatch {
        path: String,
        /// Pola glob opsional untuk filter nama file, misal "*.jpg".
        pattern: Option<String>,
    },

    // ---- Action ----
    HttpRequest {
        url: String,
        method: HttpMethod,
        #[serde(default)]
        headers: HashMap<String, String>,
        body: Option<String>,
    },

    RunShellCommand {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        working_dir: Option<String>,
    },

    ReadFile {
        path: String,
    },

    WriteFile {
        path: String,
        /// Konten yang ditulis. Bisa berisi template `{{prev.output}}`
        /// yang diisi executor dari hasil node sebelumnya.
        content: String,
    },

    ListFiles {
        path: String,
        pattern: Option<String>,
    },

    AppendFile {
        path: String,
        /// Konten yang ditambahkan ke akhir file. Bisa berisi template
        /// `{{prev.output}}`.
        content: String,
    },

    MoveFile {
        from: String,
        to: String,
    },

    CopyFile {
        from: String,
        to: String,
    },

    DeleteFile {
        path: String,
        /// Hapus isi folder juga (rekursif). Diabaikan kalau `path` adalah file.
        #[serde(default)]
        recursive: bool,
    },

    Query {
        /// Jalur ke nilai yang diambil. Untuk JSON: dipisah titik
        /// (`items.0.name`). Untuk CSV: `baris.kolom` (`1.nama` atau `0.2`).
        path: String,
        format: QueryFormat,
    },

    // ---- Logic ----
    Condition {
        /// Ekspresi JS yang dievaluasi, harus menghasilkan boolean.
        expression: String,
        on_true: Option<NodeId>,
        on_false: Option<NodeId>,
    },

    Transform {
        /// Ekspresi/skrip kecil untuk mengolah data dari node sebelumnya.
        expression: String,

        /// Bahasa expression. File lama tanpa field ini berarti JavaScript.
        #[serde(default, skip_serializing_if = "ScriptLanguage::is_javascript")]
        language: ScriptLanguage,
    },
}

impl NodeKind {
    /// Nama jenis node, sama dengan nilai field `type` di file JSON.
    pub fn type_name(&self) -> &'static str {
        match self {
            NodeKind::TriggerManual => "TriggerManual",
            NodeKind::TriggerSchedule { .. } => "TriggerSchedule",
            NodeKind::TriggerFileWatch { .. } => "TriggerFileWatch",
            NodeKind::HttpRequest { .. } => "HttpRequest",
            NodeKind::RunShellCommand { .. } => "RunShellCommand",
            NodeKind::ReadFile { .. } => "ReadFile",
            NodeKind::WriteFile { .. } => "WriteFile",
            NodeKind::ListFiles { .. } => "ListFiles",
            NodeKind::AppendFile { .. } => "AppendFile",
            NodeKind::MoveFile { .. } => "MoveFile",
            NodeKind::CopyFile { .. } => "CopyFile",
            NodeKind::DeleteFile { .. } => "DeleteFile",
            NodeKind::Query { .. } => "Query",
            NodeKind::Condition { .. } => "Condition",
            NodeKind::Transform { .. } => "Transform",
        }
    }
}

/// Format data yang dibaca node Query.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum QueryFormat {
    Json,
    Csv,
}

/// Bahasa yang dipakai node Transform.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScriptLanguage {
    #[default]
    Javascript,
    /// Butuh Python 3 terpasang di komputer user.
    Python,
}

impl ScriptLanguage {
    fn is_javascript(&self) -> bool {
        *self == ScriptLanguage::Javascript
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_baru_valid_secara_default() {
        let wf = Workflow::new_empty("Tes");
        assert!(wf.validate().is_ok());
        assert_eq!(wf.nodes.len(), 1);
    }

    #[test]
    fn validasi_gagal_kalau_entry_node_tidak_ada() {
        let mut wf = Workflow::new_empty("Tes");
        wf.entry_node = "tidak-ada".to_string();
        assert!(matches!(
            wf.validate(),
            Err(ValidationError::MissingEntryNode(_))
        ));
    }

    #[test]
    fn validasi_gagal_kalau_next_menunjuk_node_tidak_ada() {
        let mut wf = Workflow::new_empty("Tes");
        let entry_id = wf.entry_node.clone();
        wf.nodes.get_mut(&entry_id).unwrap().next = Some("hantu".to_string());
        assert!(matches!(
            wf.validate(),
            Err(ValidationError::DanglingReference { .. })
        ));
    }

    #[test]
    fn validasi_gagal_kalau_cabang_condition_menunjuk_node_tidak_ada() {
        let mut wf = Workflow::new_empty("Tes");
        let cond_id = Uuid::new_v4().to_string();
        wf.nodes.insert(
            cond_id.clone(),
            Node {
                id: cond_id.clone(),
                label: "Cek".to_string(),
                kind: NodeKind::Condition {
                    expression: "true".to_string(),
                    on_true: Some("hantu".to_string()),
                    on_false: None,
                },
                next: None,
                position: NodePosition { x: 0.0, y: 0.0 },
                run: Default::default(),
            },
        );
        let entry_id = wf.entry_node.clone();
        wf.nodes.get_mut(&entry_id).unwrap().next = Some(cond_id);
        assert!(matches!(
            wf.validate(),
            Err(ValidationError::DanglingReference { .. })
        ));
    }

    #[test]
    fn serde_roundtrip_node_kind() {
        let kind = NodeKind::HttpRequest {
            url: "https://example.com".to_string(),
            method: HttpMethod::Get,
            headers: HashMap::new(),
            body: None,
        };
        let json = serde_json::to_string(&kind).unwrap();
        let back: NodeKind = serde_json::from_str(&json).unwrap();
        matches!(back, NodeKind::HttpRequest { .. });
        assert!(json.contains("\"type\":\"HttpRequest\""));
    }
}
