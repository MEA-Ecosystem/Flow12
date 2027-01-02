//! Model data inti Flow12: `Workflow` dan `Node`.
//!
//! Satu [`Workflow`] adalah satu graph yang terdiri dari beberapa [`Node`]
//! yang saling terhubung lewat `next` (untuk alur normal) atau cabang
//! khusus: `on_true` / `on_false` ([`NodeKind::Condition`]), `cases` /
//! `default` ([`NodeKind::Switch`]), `body` ([`NodeKind::ForEach`]), dan
//! `branches` ([`NodeKind::Parallel`]).
//!
//! Setiap workflow punya tepat satu node trigger (ditandai lewat
//! [`NodeKind`] varian trigger: `Manual`, `Schedule`, `FileWatch`).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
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

    /// Dibuat atau diubah oleh AI (lewat MCP), atau diimpor, dan belum diperiksa
    /// user. Selama true, workflow nonaktif dan AI hanya bisa mengaktifkannya
    /// dengan persetujuan eksplisit user di chat; user juga bisa mengaktifkannya
    /// di aplikasi (mengaktifkan menghapus tanda ini).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending_review: bool,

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
            pending_review: false,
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

        self.check_cycles()?;
        self.check_branches()?;
        self.check_fields()
    }

    /// Isian node baru yang bisa diperiksa tanpa menjalankan apa pun.
    fn check_fields(&self) -> Result<(), ValidationError> {
        for (id, node) in &self.nodes {
            let reason = match &node.kind {
                NodeKind::TriggerWebhook { path, secret_var } => {
                    if !crate::webhook::valid_path(path) {
                        Some("path webhook harus 1-40 karakter: huruf kecil, angka, - atau _")
                    } else if secret_var.trim().is_empty() {
                        Some("secret_var wajib diisi (nama variable berisi kunci webhook)")
                    } else {
                        None
                    }
                }
                NodeKind::TriggerSystemEvent { event: SystemEvent::BatteryLow, threshold }
                    if !(1..=99).contains(threshold) =>
                {
                    Some("threshold baterai harus 1-99")
                }
                NodeKind::Email { host, port, username, password_var, to, .. }
                    if [host, username, password_var, to].iter().any(|v| v.trim().is_empty())
                        || *port == 0 =>
                {
                    Some("host, port, username, password_var, dan to wajib diisi")
                }
                NodeKind::DownloadFile { url, path, max_mb, .. }
                    if url.trim().is_empty() || path.trim().is_empty() || !(1..=2048).contains(max_mb) =>
                {
                    Some("url dan path wajib diisi, max_mb 1-2048")
                }
                NodeKind::Telegram { token_var, chat_id, .. }
                    if token_var.trim().is_empty() || chat_id.trim().is_empty() =>
                {
                    Some("token_var (nama variable bot token) dan chat_id wajib diisi")
                }
                NodeKind::Discord { webhook_var, .. } if webhook_var.trim().is_empty() => {
                    Some("webhook_var (nama variable berisi URL webhook) wajib diisi")
                }
                NodeKind::While { condition, max_iterations, interval_secs, .. }
                    if condition.trim().is_empty()
                        || !(1..=1000).contains(max_iterations)
                        || *interval_secs > 3600 =>
                {
                    Some("While: kondisi wajib diisi, max_iterations 1-1000, interval_secs 0-3600")
                }
                NodeKind::Regex { pattern, .. }
                    if pattern.is_empty()
                        || pattern.len() > 2000
                        || regex::RegexBuilder::new(pattern).size_limit(1 << 20).build().is_err() =>
                {
                    Some("pola regex kosong, terlalu panjang (maks. 2000), atau tidak valid")
                }
                NodeKind::Archive { source, dest, .. }
                    if source.trim().is_empty() || dest.trim().is_empty() =>
                {
                    Some("source dan dest wajib diisi")
                }
                NodeKind::SetVariable { name, .. }
                    if name.is_empty()
                        || !name.chars().enumerate().all(|(i, c)| {
                            c == '_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit())
                        }) =>
                {
                    Some("nama variable harus berupa huruf/angka/_ dan tidak diawali angka")
                }
                _ => None,
            };
            if let Some(reason) = reason {
                return Err(ValidationError::InvalidNode { node: id.clone(), reason: reason.to_string() });
            }
        }
        // Webhook dengan path sama di dua workflow dicek saat menyimpan (storage).
        Ok(())
    }

    /// ID semua workflow anak yang dipanggil lewat node SubWorkflow
    /// (tanpa duplikat, urutan tidak dijamin).
    pub fn sub_workflow_ids(&self) -> Vec<Uuid> {
        let mut ids: Vec<Uuid> = self
            .nodes
            .values()
            .filter_map(|n| match &n.kind {
                NodeKind::SubWorkflow { workflow_id } => Some(*workflow_id),
                _ => None,
            })
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Semua node yang bisa dicapai dari `start` (termasuk `start`).
    fn reachable(&self, start: &NodeId) -> HashSet<NodeId> {
        let mut seen = HashSet::new();
        let mut stack = vec![start.clone()];
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(node) = self.nodes.get(&id) {
                stack.extend(node.referenced_next_ids());
            }
        }
        seen
    }

    /// Jalur anak (isi ForEach, cabang Parallel) berjalan sendiri sampai
    /// habis, jadi tidak boleh berbagi node dengan jalur lanjutan node
    /// pemiliknya atau dengan jalur anak lain. Kalau berbagi, node itu
    /// akan terjalankan dua kali (atau bersamaan).
    fn check_branches(&self) -> Result<(), ValidationError> {
        for (id, node) in &self.nodes {
            let starts = node.branch_starts();
            if starts.is_empty() {
                continue;
            }
            let mut claimed: HashSet<NodeId> = match &node.next {
                Some(next) => self.reachable(next),
                None => HashSet::new(),
            };
            for start in &starts {
                for reached in self.reachable(start) {
                    if !claimed.insert(reached.clone()) {
                        return Err(ValidationError::SharedBranch {
                            owner: id.clone(),
                            node: reached,
                        });
                    }
                }
            }
        }
        Ok(())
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

    #[error("node '{node}' tidak valid: {reason}")]
    InvalidNode { node: NodeId, reason: String },
    #[error("node '{node}' dipakai bersama oleh jalur anak node '{owner}' dan jalur lain; tiap jalur anak harus punya node sendiri")]
    SharedBranch { owner: NodeId, node: NodeId },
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
    /// Node `Condition` dan `Switch` tidak memakai field ini — mereka
    /// memilih jalur lewat field di dalam `NodeKind`-nya. `ForEach` dan
    /// `Parallel` memakainya sebagai jalur lanjutan setelah semua selesai.
    pub next: Option<NodeId>,

    pub position: NodePosition,

    #[serde(flatten)]

    pub run: RunOptions,
}

impl Node {
    /// Semua NodeId yang direferensikan node ini sebagai tujuan alur
    /// berikutnya — dipakai untuk validasi struktural.
    pub(crate) fn referenced_next_ids(&self) -> Vec<NodeId> {
        let mut ids = Vec::new();
        if let Some(n) = &self.next {
            ids.push(n.clone());
        }
        match &self.kind {
            NodeKind::Condition {
                on_true, on_false, ..
            } => {
                ids.extend(on_true.iter().cloned());
                ids.extend(on_false.iter().cloned());
            }
            NodeKind::Switch { cases, default, .. } => {
                ids.extend(cases.iter().filter_map(|c| c.next.clone()));
                ids.extend(default.iter().cloned());
            }
            NodeKind::ForEach { body, .. } => ids.extend(body.iter().cloned()),
            NodeKind::Parallel { branches } => ids.extend(branches.iter().cloned()),
            NodeKind::TryCatch { body, on_error } => {
                ids.extend(body.iter().cloned());
                ids.extend(on_error.iter().cloned());
            }
            NodeKind::While { body, .. } => ids.extend(body.iter().cloned()),
            _ => {}
        }
        ids
    }

    /// Awal jalur anak yang dijalankan sendiri oleh engine (bukan lewat
    /// `next`): isi ForEach dan cabang-cabang Parallel.
    pub(crate) fn branch_starts(&self) -> Vec<NodeId> {
        match &self.kind {
            NodeKind::ForEach { body, .. } => body.iter().cloned().collect(),
            NodeKind::Parallel { branches } => branches.clone(),
            NodeKind::TryCatch { body, on_error } => {
                body.iter().chain(on_error.iter()).cloned().collect()
            }
            NodeKind::While { body, .. } => body.iter().cloned().collect(),
            _ => Vec::new(),
        }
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

/// Perlakuan untuk jadwal yang terlewat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatchUp {
    /// Dilewati; tunggu jadwal berikutnya.
    #[default]
    Skip,
    /// Dijalankan satu kali, berapa pun yang terlewat.
    Once,
    /// Dijalankan untuk tiap jadwal yang terlewat (dibatasi).
    All,
}

impl CatchUp {
    fn is_skip(&self) -> bool {
        *self == CatchUp::Skip
    }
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
        /// Apa yang dilakukan pada jadwal yang terlewat saat komputer mati/tidur.
        #[serde(default, skip_serializing_if = "CatchUp::is_skip")]
        catch_up: CatchUp,
    },

    /// Workflow berjalan ketika ada perubahan file di folder yang dipantau.
    TriggerFileWatch {
        path: String,
        /// Pola glob opsional untuk filter nama file, misal "*.jpg".
        pattern: Option<String>,
    },

    /// Workflow berjalan saat ada permintaan POST ke `/hook/<path>?key=...`
    /// di server HTTP Flow12 (butuh akses jarak jauh menyala). Isi permintaan
    /// jadi output node ini. Kunci diambil dari variable rahasia `secret_var`;
    /// nilainya tidak pernah dikirim ke UI atau AI.
    TriggerWebhook {
        /// Nama jalur: huruf kecil, angka, `-`, `_` (maks. 40 karakter).
        path: String,
        /// Nama variable (sebaiknya rahasia) yang berisi kunci. Wajib.
        secret_var: String,
    },

    /// Workflow berjalan saat kejadian sistem: daemon mulai (sekali per
    /// daemon dijalankan) atau baterai turun ke `threshold`% saat tidak diisi
    /// daya (sekali sampai baterai pulih). Output: persen baterai, atau kosong.
    TriggerSystemEvent {
        event: SystemEvent,
        /// Hanya untuk `battery_low`: 1 sampai 99 (bawaan 20).
        #[serde(default = "default_battery_threshold")]
        threshold: u8,
    },

    // ---- Action ----
    /// Notifikasi desktop. `title` dan `message` boleh berisi template.
    Notify {
        title: String,
        message: String,
    },

    /// Kirim pesan lewat bot Telegram. `token_var` = NAMA variable berisi
    /// bot token (nilainya hanya dibaca daemon). `chat_id` dan `text` boleh
    /// template. Data masuk diteruskan apa adanya.
    Telegram {
        token_var: String,
        chat_id: String,
        text: String,
    },

    /// Kirim pesan ke webhook Discord. `webhook_var` = NAMA variable berisi
    /// URL webhook (URL itu sendiri rahasia). Data masuk diteruskan.
    Discord {
        webhook_var: String,
        content: String,
    },

    /// Kirim email lewat SMTP. `password_var` = NAMA variable berisi sandi
    /// (nilainya hanya dibaca daemon). Data masuk diteruskan.
    Email {
        host: String,
        #[serde(default = "default_smtp_port")]
        port: u16,
        #[serde(default)]
        security: SmtpSecurity,
        username: String,
        password_var: String,
        /// Kosong = sama dengan `username`.
        #[serde(default)]
        from: String,
        /// Boleh lebih dari satu, dipisah koma.
        to: String,
        subject: String,
        body: String,
        /// Path lampiran, satu per baris.
        #[serde(default)]
        attachments: String,
    },

    /// Mengunduh URL ke file. Output = path file.
    DownloadFile {
        url: String,
        path: String,
        #[serde(default)]
        headers: HashMap<String, String>,
        #[serde(default)]
        overwrite: bool,
        #[serde(default = "default_download_mb")]
        max_mb: u64,
    },

    /// Menulis variable plaintext dari nilai (template boleh). Data masuk
    /// diteruskan apa adanya. Tidak bisa menyentuh variable rahasia.
    SetVariable {
        name: String,
        value: String,
    },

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

    /// Browser khusus AI (lihat `browser.rs`).
    BrowserOpen {
        profile: String,
        url: String,
    },
    BrowserClick {
        profile: String,
        /// Teks label elemen, atau selector CSS.
        target: String,
    },
    BrowserType {
        profile: String,
        target: String,
        text: String,
        #[serde(default)]
        submit: bool,
    },
    BrowserRead {
        profile: String,
        /// Selector CSS; kosong = seluruh halaman.
        #[serde(default)]
        selector: String,
    },

    BrowserSelect {
        profile: String,
        target: String,
        /// Teks atau value pilihan pada dropdown.
        option: String,
    },
    BrowserWait {
        profile: String,
        /// Teks yang terlihat atau selector CSS.
        target: String,
        #[serde(default = "default_wait_seconds")]
        seconds: u64,
    },
    BrowserScreenshot {
        profile: String,
        /// File tujuan; `.png` = PNG, selain itu JPEG.
        path: String,
    },
    /// Berhenti sampai user menyetujui di aplikasi (lihat `approval.rs`).
    Approval {
        message: String,
        #[serde(default = "default_approval_minutes")]
        minutes: u64,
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

    /// Menunggu sebentar (maksimal 1 jam), lalu meneruskan data apa adanya.
    Delay { seconds: u64 },

    /// Bercabang ke banyak jalur. `expression` (JavaScript) menghasilkan
    /// teks; jalur dipilih dari `cases` yang `value`-nya sama persis,
    /// kalau tidak ada yang cocok memakai `default`.
    Switch {
        expression: String,
        #[serde(default)]
        cases: Vec<SwitchCase>,
        #[serde(default)]
        default: Option<NodeId>,
    },

    /// Menjalankan jalur `body` sekali untuk tiap item di data masuk
    /// (array JSON, atau satu item per baris). Kalau `concurrency` > 1,
    /// beberapa item diproses bersamaan di thread terpisah. Hasilnya
    /// array JSON berisi output akhir tiap item (urutan sama dengan
    /// inputnya), lalu alur lanjut lewat `next`.
    ForEach {
        body: Option<NodeId>,
        /// Jumlah item yang diproses bersamaan, 1 sampai 16.
        #[serde(default = "default_concurrency")]
        concurrency: u8,
    },

    /// Menjalankan beberapa jalur sekaligus di thread terpisah dan
    /// menunggu semuanya selesai. Tiap jalur menerima data masuk yang
    /// sama; hasilnya array JSON berisi output akhir tiap jalur, lalu
    /// alur lanjut lewat `next`.
    Parallel {
        #[serde(default)]
        branches: Vec<NodeId>,
    },

    /// Mencatat pesan (template boleh) ke riwayat run untuk debug. Data masuk
    /// diteruskan apa adanya; isi rahasia disensor di catatan.
    Log {
        message: String,
    },

    /// Mengubah teks dengan regex (crate `regex`, waktu linear, tanpa
    /// backtracking). `input` kosong = pakai data masuk.
    Regex {
        #[serde(default)]
        mode: RegexMode,
        pattern: String,
        /// Hanya untuk `replace`; `$1` mengacu ke grup.
        #[serde(default)]
        replacement: String,
        /// Nomor grup yang diambil untuk `find` dan `all` (0 = seluruh cocokan).
        #[serde(default)]
        group: u8,
        #[serde(default)]
        input: Option<String>,
    },

    /// Menyusun teks dari template (`{{prev.output}}`, `{{var.NAMA}}`).
    Template {
        template: String,
    },

    /// Zip atau ekstrak zip. Output: path hasil.
    Archive {
        mode: ArchiveMode,
        source: String,
        dest: String,
    },

    /// Baca atau tulis clipboard sistem lewat program bawaan OS.
    Clipboard {
        mode: ClipboardMode,
        /// Hanya untuk `write` (template boleh).
        #[serde(default)]
        text: String,
    },

    /// Mengulang jalur `body` selama `condition` benar (diuji dengan data
    /// saat ini, dimulai dari data masuk). Output tiap putaran jadi data
    /// putaran berikutnya. Gagal kalau melewati `max_iterations`.
    While {
        condition: String,
        body: Option<NodeId>,
        #[serde(default = "default_max_iterations")]
        max_iterations: u32,
        /// Jeda antarputaran, detik.
        #[serde(default)]
        interval_secs: u64,
    },

    /// Menjalankan jalur `body`. Kalau ada node di dalamnya gagal, jalur
    /// `on_error` dijalankan dengan pesan error sebagai data masuk, lalu alur
    /// lanjut lewat `next` (error dianggap sudah ditangani). Tanpa `on_error`,
    /// error diabaikan dan pesannya diteruskan sebagai data.
    TryCatch {
        body: Option<NodeId>,
        #[serde(default)]
        on_error: Option<NodeId>,
    },

    /// Menjalankan workflow lain (anak) sebagai satu langkah. Yang disimpan
    /// hanya ID-nya, bukan salinan isinya: workflow anak dibaca dari file
    /// aslinya setiap kali dijalankan, jadi perubahan di workflow asli
    /// langsung berlaku di semua workflow yang memakainya.
    ///
    /// Data masuk node ini menjadi input node pertama workflow anak, dan
    /// output akhir workflow anak menjadi output node ini. Hanya
    /// `next` yang dipakai sebagai lanjutan.
    SubWorkflow { workflow_id: Uuid },
}

fn default_concurrency() -> u8 {
    1
}

/// Satu cabang node [`NodeKind::Switch`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwitchCase {
    /// Nilai yang dicocokkan persis dengan hasil ekspresi.
    pub value: String,
    pub next: Option<NodeId>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SmtpSecurity {
    /// Mulai polos lalu wajib naik ke TLS (biasanya port 587).
    #[default]
    Starttls,
    /// TLS sejak awal (biasanya port 465).
    Tls,
}

fn default_smtp_port() -> u16 {
    587
}

fn default_download_mb() -> u64 {
    200
}

impl NodeKind {
    /// Nama jenis node, sama dengan nilai field `type` di file JSON.
    pub fn type_name(&self) -> &'static str {
        match self {
            NodeKind::TriggerManual => "TriggerManual",
            NodeKind::TriggerSchedule { .. } => "TriggerSchedule",
            NodeKind::TriggerFileWatch { .. } => "TriggerFileWatch",
            NodeKind::TriggerWebhook { .. } => "TriggerWebhook",
            NodeKind::TriggerSystemEvent { .. } => "TriggerSystemEvent",
            NodeKind::Telegram { .. } => "Telegram",
            NodeKind::Email { .. } => "Email",
            NodeKind::DownloadFile { .. } => "DownloadFile",
            NodeKind::Discord { .. } => "Discord",
            NodeKind::Notify { .. } => "Notify",
            NodeKind::SetVariable { .. } => "SetVariable",
            NodeKind::HttpRequest { .. } => "HttpRequest",
            NodeKind::RunShellCommand { .. } => "RunShellCommand",
            NodeKind::ReadFile { .. } => "ReadFile",
            NodeKind::WriteFile { .. } => "WriteFile",
            NodeKind::BrowserOpen { .. } => "BrowserOpen",
            NodeKind::BrowserClick { .. } => "BrowserClick",
            NodeKind::BrowserType { .. } => "BrowserType",
            NodeKind::BrowserRead { .. } => "BrowserRead",
            NodeKind::BrowserSelect { .. } => "BrowserSelect",
            NodeKind::BrowserWait { .. } => "BrowserWait",
            NodeKind::BrowserScreenshot { .. } => "BrowserScreenshot",
            NodeKind::Approval { .. } => "Approval",
            NodeKind::ListFiles { .. } => "ListFiles",
            NodeKind::AppendFile { .. } => "AppendFile",
            NodeKind::MoveFile { .. } => "MoveFile",
            NodeKind::CopyFile { .. } => "CopyFile",
            NodeKind::DeleteFile { .. } => "DeleteFile",
            NodeKind::Query { .. } => "Query",
            NodeKind::Condition { .. } => "Condition",
            NodeKind::Transform { .. } => "Transform",
            NodeKind::Delay { .. } => "Delay",
            NodeKind::Switch { .. } => "Switch",
            NodeKind::ForEach { .. } => "ForEach",
            NodeKind::Parallel { .. } => "Parallel",
            NodeKind::TryCatch { .. } => "TryCatch",
            NodeKind::Log { .. } => "Log",
            NodeKind::Regex { .. } => "Regex",
            NodeKind::Template { .. } => "Template",
            NodeKind::Archive { .. } => "Archive",
            NodeKind::Clipboard { .. } => "Clipboard",
            NodeKind::While { .. } => "While",
            NodeKind::SubWorkflow { .. } => "SubWorkflow",
        }
    }
}

fn default_wait_seconds() -> u64 {
    30
}

fn default_approval_minutes() -> u64 {
    10
}

fn default_max_iterations() -> u32 {
    100
}

fn default_battery_threshold() -> u8 {
    20
}

/// Jenis kejadian untuk TriggerSystemEvent.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SystemEvent {
    Startup,
    BatteryLow,
}

/// Cara kerja node Regex.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RegexMode {
    /// Cocokan pertama (kosong kalau tidak ada).
    #[default]
    Find,
    /// Semua cocokan sebagai array JSON.
    All,
    /// Ganti semua cocokan dengan `replacement`.
    Replace,
    /// "true" atau "false".
    Test,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ArchiveMode {
    Zip,
    Unzip,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ClipboardMode {
    Read,
    Write,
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

    fn simpul(id: &str, kind: NodeKind, next: Option<&str>) -> Node {
        Node {
            id: id.to_string(),
            label: id.to_string(),
            kind,
            next: next.map(str::to_string),
            position: NodePosition { x: 0.0, y: 0.0 },
            run: Default::default(),
        }
    }

    fn wf_dengan(nodes: Vec<Node>) -> Workflow {
        let mut wf = Workflow::new_empty("Tes");
        wf.nodes.clear();
        wf.entry_node = nodes[0].id.clone();
        for node in nodes {
            wf.nodes.insert(node.id.clone(), node);
        }
        wf
    }

    #[test]
    fn cabang_parallel_terpisah_valid() {
        let wf = wf_dengan(vec![
            simpul("p", NodeKind::Parallel { branches: vec!["a".into(), "b".into()] }, Some("akhir")),
            simpul("a", NodeKind::TriggerManual, None),
            simpul("b", NodeKind::TriggerManual, None),
            simpul("akhir", NodeKind::TriggerManual, None),
        ]);
        assert!(wf.validate().is_ok());
    }

    #[test]
    fn cabang_parallel_berbagi_node_ditolak() {
        let wf = wf_dengan(vec![
            simpul("p", NodeKind::Parallel { branches: vec!["a".into(), "b".into()] }, None),
            simpul("a", NodeKind::TriggerManual, Some("sama")),
            simpul("b", NodeKind::TriggerManual, Some("sama")),
            simpul("sama", NodeKind::TriggerManual, None),
        ]);
        assert!(matches!(wf.validate(), Err(ValidationError::SharedBranch { .. })));
    }

    #[test]
    fn isi_foreach_menyambung_ke_jalur_lanjutan_ditolak() {
        let wf = wf_dengan(vec![
            simpul("f", NodeKind::ForEach { body: Some("isi".into()), concurrency: 1 }, Some("akhir")),
            simpul("isi", NodeKind::TriggerManual, Some("akhir")),
            simpul("akhir", NodeKind::TriggerManual, None),
        ]);
        assert!(matches!(wf.validate(), Err(ValidationError::SharedBranch { .. })));
    }

    #[test]
    fn switch_menunjuk_node_tidak_ada_ditolak() {
        let wf = wf_dengan(vec![simpul(
            "s",
            NodeKind::Switch {
                expression: "prev".into(),
                cases: vec![SwitchCase { value: "x".into(), next: Some("hantu".into()) }],
                default: None,
            },
            None,
        )]);
        assert!(matches!(wf.validate(), Err(ValidationError::DanglingReference { .. })));
    }

    #[test]
    fn foreach_tanpa_concurrency_di_file_berarti_satu() {
        let kind: NodeKind = serde_json::from_str(r#"{"type":"ForEach","body":null}"#).unwrap();
        match kind {
            NodeKind::ForEach { concurrency, .. } => assert_eq!(concurrency, 1),
            _ => panic!("bukan ForEach"),
        }
    }

    #[test]
    fn sub_workflow_tersimpan_sebagai_id_saja() {
        let id = Uuid::new_v4();
        let kind = NodeKind::SubWorkflow { workflow_id: id };
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(json, format!(r#"{{"type":"SubWorkflow","workflow_id":"{id}"}}"#));
        let back: NodeKind = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, NodeKind::SubWorkflow { workflow_id } if workflow_id == id));
    }

    #[test]
    fn sub_workflow_ids_tanpa_duplikat() {
        let anak = Uuid::new_v4();
        let wf = wf_dengan(vec![
            simpul("a", NodeKind::SubWorkflow { workflow_id: anak }, Some("b")),
            simpul("b", NodeKind::SubWorkflow { workflow_id: anak }, None),
        ]);
        assert!(wf.validate().is_ok());
        assert_eq!(wf.sub_workflow_ids(), vec![anak]);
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
