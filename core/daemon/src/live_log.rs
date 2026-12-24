//! Log real-time: peristiwa eksekusi yang sedang berjalan, ditampung di
//! memori daemon dan diambil UI lewat IPC (`Request::Events`).
//!
//! Ini pelengkap, bukan pengganti, `run_log` (yang mencatat hasil akhir ke
//! file). Isinya hilang saat daemon berhenti, dan hanya memuat eksekusi
//! yang dijalankan oleh daemon ini (jadwal, pantau file, dan tombol Jalankan).
//!
//! UI memakai polling: ia mengirim `since` (nomor urut terakhir yang sudah
//! diterima) dan mendapat peristiwa yang lebih baru. Cara ini cocok dengan
//! IPC satu-permintaan-satu-balasan yang sudah ada.

use crate::executor::{execute_from, Execution, NodeRunner, RunEvent, Status};
use crate::model::{NodeId, ValidationError, Workflow};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use uuid::Uuid;

/// Batas peristiwa yang disimpan; yang paling lama dibuang lebih dulu.
const CAPACITY: usize = 500;

/// Batas panjang output langkah yang berhasil (dalam karakter). Output
/// penuh tetap ada di `Execution` dan log file; di sini hanya untuk tampilan.
const OUTPUT_PREVIEW_CHARS: usize = 5000;

/// Pesan error hampir tidak pernah dipotong, karena justru itu yang paling
/// perlu dibaca. Hanya yang melewati batas ini (mis. stderr atau isi respons
/// HTTP yang sangat besar) diringkas, dengan bagian tengah yang dibuang:
/// awal dan akhir (tempat ujung stack trace biasanya ada) tetap utuh.
const ERROR_PREVIEW_CHARS: usize = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveKind {
    RunStarted,
    StepStarted {
        node_id: NodeId,
        label: String,
    },
    StepRetry {
        node_id: NodeId,
        label: String,
        attempt: u8,
        error: String,
    },
    StepFinished {
        node_id: NodeId,
        label: String,
        status: Status,
        output: String,
    },
    RunFinished {
        status: Status,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveEvent {
    /// Naik terus selama daemon hidup, mulai dari 1.
    pub seq: u64,
    pub at: DateTime<Utc>,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub run_id: Uuid,
    #[serde(flatten)]
    pub kind: LiveKind,
}

/// Jawaban atas satu kali polling.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Batch {
    /// Identitas proses daemon ini. Kalau berubah, daemon sudah restart
    /// dan nomor urut mulai lagi: UI harus membuang peristiwa lamanya.
    pub epoch: u64,
    /// Kirim nilai ini sebagai `since` pada polling berikutnya.
    pub next: u64,
    pub events: Vec<LiveEvent>,
}

struct Bus {
    last_seq: u64,
    events: VecDeque<LiveEvent>,
}

static BUS: Mutex<Bus> = Mutex::new(Bus {
    last_seq: 0,
    events: VecDeque::new(),
});

fn epoch() -> u64 {
    static EPOCH: OnceLock<u64> = OnceLock::new();
    *EPOCH.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_millis() as u64)
    })
}

fn publish(workflow: &Workflow, run_id: Uuid, kind: LiveKind) {
    // Mutex yang "keracunan" tidak boleh membuat eksekusi workflow ikut gagal.
    let mut bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
    bus.last_seq += 1;
    let event = LiveEvent {
        seq: bus.last_seq,
        at: Utc::now(),
        workflow_id: workflow.id,
        workflow_name: workflow.name.clone(),
        run_id,
        kind,
    };
    if bus.events.len() == CAPACITY {
        bus.events.pop_front();
    }
    bus.events.push_back(event);
}

/// Peristiwa dengan nomor urut lebih besar dari `since`.
pub fn poll(since: u64) -> Batch {
    let bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
    // `since` lebih besar dari yang pernah ada berarti klien masih membawa
    // nomor dari daemon sebelumnya: kirim semuanya dari awal.
    let since = if since > bus.last_seq { 0 } else { since };
    Batch {
        epoch: epoch(),
        next: bus.last_seq,
        events: bus
            .events
            .iter()
            .filter(|e| e.seq > since)
            .cloned()
            .collect(),
    }
}

fn preview(output: &str) -> String {
    match output.char_indices().nth(OUTPUT_PREVIEW_CHARS) {
        Some((cut, _)) => format!("{}…", &output[..cut]),
        None => output.to_string(),
    }
}

/// Seperti [`preview`], tapi untuk pesan error: lihat [`ERROR_PREVIEW_CHARS`].
fn preview_error(message: &str) -> String {
    let total = message.chars().count();
    if total <= ERROR_PREVIEW_CHARS {
        return message.to_string();
    }
    let half = ERROR_PREVIEW_CHARS / 2;
    let head_end = message.char_indices().nth(half).map_or(message.len(), |(i, _)| i);
    let tail_start = message
        .char_indices()
        .nth(total - half)
        .map_or(message.len(), |(i, _)| i);
    format!(
        "{}\n… ({} karakter dilewati; pesan lengkap ada di Riwayat) …\n{}",
        &message[..head_end],
        total - 2 * half,
        &message[tail_start..]
    )
}

/// Menandai eksekusi sebagai gagal kalau thread-nya panik di tengah jalan,
/// supaya UI tidak menampilkan "sedang berjalan" selamanya.
struct PanicGuard<'a> {
    workflow: &'a Workflow,
    run_id: Option<Uuid>,
    finished: bool,
}

impl Drop for PanicGuard<'_> {
    fn drop(&mut self) {
        if let (Some(run_id), false) = (self.run_id, self.finished) {
            publish(
                self.workflow,
                run_id,
                LiveKind::RunFinished {
                    status: Status::Failed,
                },
            );
        }
    }
}

/// Seperti [`crate::executor::execute_with`], sambil menerbitkan peristiwa
/// ke log real-time. Dipakai oleh daemon untuk semua eksekusinya.
pub fn execute_live(
    workflow: &Workflow,
    runner: &dyn NodeRunner,
    input: &str,
) -> Result<Execution, ValidationError> {
    execute_live_from(workflow, runner, &workflow.entry_node, input)
}

/// Seperti [`execute_live`], mulai dari node `start`.
pub fn execute_live_from(
    workflow: &Workflow,
    runner: &dyn NodeRunner,
    start: &str,
    input: &str,
) -> Result<Execution, ValidationError> {
    let mut guard = PanicGuard {
        workflow,
        run_id: None,
        finished: false,
    };
    let mut run_id = Uuid::nil();

    let result = execute_from(workflow, runner, start, input, &mut |event| match event {
        RunEvent::Started { run_id: id } => {
            run_id = id;
            guard.run_id = Some(id);
            publish(workflow, id, LiveKind::RunStarted);
        }
        RunEvent::StepStarted { node } => publish(
            workflow,
            run_id,
            LiveKind::StepStarted {
                node_id: node.id.clone(),
                label: node.label.clone(),
            },
        ),
        RunEvent::StepRetry {
            node,
            attempt,
            error,
        } => publish(
            workflow,
            run_id,
            LiveKind::StepRetry {
                node_id: node.id.clone(),
                label: node.label.clone(),
                attempt,
                error: preview_error(error),
            },
        ),
        RunEvent::StepFinished { node, step } => publish(
            workflow,
            run_id,
            LiveKind::StepFinished {
                node_id: node.id.clone(),
                label: node.label.clone(),
                status: step.status,
                // Output langkah gagal adalah pesan error-nya.
                output: match step.status {
                    Status::Failed => preview_error(&step.output),
                    Status::Success => preview(&step.output),
                },
            },
        ),
        RunEvent::Finished { execution } => {
            guard.finished = true;
            publish(
                workflow,
                run_id,
                LiveKind::RunFinished {
                    status: execution.status,
                },
            );
        }
    });
    guard.finished = true;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::{Outcome, NodeRunner};
    use crate::model::{Node, NodeKind, NodePosition};

    struct Fake;
    impl NodeRunner for Fake {
        fn run(&self, node: &Node, prev: &str) -> Result<Outcome, String> {
            if node.label == "gagal" {
                return Err("rusak".into());
            }
            Ok(Outcome {
                output: format!("{prev}>{}", node.label),
                next: node.next.clone(),
            })
        }
    }

    fn rantai(labels: &[&str]) -> Workflow {
        let mut wf = Workflow::new_empty("Rantai");
        wf.nodes.clear();
        for (i, label) in labels.iter().enumerate() {
            wf.nodes.insert(
                i.to_string(),
                Node {
                    id: i.to_string(),
                    label: label.to_string(),
                    kind: NodeKind::TriggerManual,
                    next: (i + 1 < labels.len()).then(|| (i + 1).to_string()),
                    position: NodePosition { x: 0.0, y: 0.0 },
                    run: Default::default(),
                },
            );
        }
        wf.entry_node = "0".into();
        wf
    }

    /// Bus bersifat global dan tes jalan paralel, jadi tiap tes menyaring
    /// peristiwa miliknya lewat `workflow_id`.
    fn milik(wf: &Workflow, since: u64) -> Vec<LiveEvent> {
        poll(since)
            .events
            .into_iter()
            .filter(|e| e.workflow_id == wf.id)
            .collect()
    }

    #[test]
    fn urutan_peristiwa_eksekusi_sukses() {
        let wf = rantai(&["a", "b"]);
        let run = execute_live(&wf, &Fake, "").unwrap();
        let events = milik(&wf, 0);
        let kinds: Vec<&str> = events
            .iter()
            .map(|e| match &e.kind {
                LiveKind::RunStarted => "mulai",
                LiveKind::StepStarted { .. } => "node-mulai",
                LiveKind::StepRetry { .. } => "ulang",
                LiveKind::StepFinished { .. } => "node-selesai",
                LiveKind::RunFinished { .. } => "selesai",
            })
            .collect();
        assert_eq!(
            kinds,
            ["mulai", "node-mulai", "node-selesai", "node-mulai", "node-selesai", "selesai"]
        );
        assert!(events.iter().all(|e| e.run_id == run.id));
        assert!(events.windows(2).all(|w| w[0].seq < w[1].seq));
    }

    #[test]
    fn kegagalan_tercatat_dan_berhenti() {
        let wf = rantai(&["a", "gagal", "c"]);
        execute_live(&wf, &Fake, "").unwrap();
        let events = milik(&wf, 0);
        assert!(matches!(
            events.last().unwrap().kind,
            LiveKind::RunFinished { status: Status::Failed }
        ));
        assert!(events.iter().any(|e| matches!(
            &e.kind,
            LiveKind::StepFinished { status: Status::Failed, output, .. } if output == "rusak"
        )));
        // Node "c" tidak pernah dimulai.
        assert!(!events.iter().any(|e| matches!(
            &e.kind,
            LiveKind::StepStarted { label, .. } if label == "c"
        )));
    }

    #[test]
    fn poll_hanya_memberi_yang_baru() {
        let wf = rantai(&["a"]);
        execute_live(&wf, &Fake, "").unwrap();
        let batch = poll(0);
        assert!(poll(batch.next).events.iter().all(|e| e.workflow_id != wf.id));
        // Nomor dari daemon lama (lebih besar dari yang ada) diperlakukan sebagai dari awal.
        assert!(!milik(&wf, u64::MAX).is_empty());
    }

    /// Gagal sekali, lalu berhasil.
    struct Flaky(std::sync::atomic::AtomicU32);
    impl NodeRunner for Flaky {
        fn run(&self, node: &Node, _prev: &str) -> Result<Outcome, String> {
            if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                return Err("belum siap".into());
            }
            Ok(Outcome {
                output: "oke".into(),
                next: node.next.clone(),
            })
        }
    }

    #[test]
    fn percobaan_ulang_terlihat_sebelum_node_selesai() {
        let mut wf = rantai(&["a"]);
        wf.nodes.get_mut("0").unwrap().run.retries = 1;
        let run = execute_live(&wf, &Flaky(Default::default()), "").unwrap();
        assert_eq!(run.status, Status::Success);

        let events = milik(&wf, 0);
        let retry = events
            .iter()
            .position(|e| matches!(&e.kind, LiveKind::StepRetry { attempt: 1, error, .. } if error == "belum siap"))
            .expect("harus ada peristiwa coba ulang");
        let selesai = events
            .iter()
            .position(|e| matches!(e.kind, LiveKind::StepFinished { status: Status::Success, .. }))
            .expect("node akhirnya berhasil");
        assert!(retry < selesai);
    }

    #[test]
    fn output_panjang_dipotong_tanpa_merusak_karakter() {
        let panjang = "é".repeat(OUTPUT_PREVIEW_CHARS + 50);
        let hasil = preview(&panjang);
        assert_eq!(hasil.chars().count(), OUTPUT_PREVIEW_CHARS + 1);
        assert!(hasil.ends_with('…'));
        assert_eq!(preview("pendek"), "pendek");
    }

    #[test]
    fn error_panjang_tidak_dipotong_seperti_output_biasa() {
        // Lebih panjang dari batas output biasa, tapi masih di bawah batas error.
        let error = format!("awal {} akhir", "x".repeat(OUTPUT_PREVIEW_CHARS * 2));
        assert_eq!(preview_error(&error), error);
        assert_ne!(preview(&error), error);
    }

    #[test]
    fn error_raksasa_menyisakan_awal_dan_akhir() {
        let error = format!("AWAL{}AKHIR", "é".repeat(ERROR_PREVIEW_CHARS * 3));
        let hasil = preview_error(&error);
        assert!(hasil.starts_with("AWAL"));
        assert!(hasil.ends_with("AKHIR"));
        assert!(hasil.contains("karakter dilewati"));
        assert!(hasil.chars().count() < ERROR_PREVIEW_CHARS + 100);
    }

    #[test]
    fn langkah_gagal_membawa_pesan_error_utuh() {
        struct Rusak(String);
        impl NodeRunner for Rusak {
            fn run(&self, _: &Node, _: &str) -> Result<Outcome, String> {
                Err(self.0.clone())
            }
        }
        let pesan = format!("stderr: {}", "baris error\n".repeat(1000)); // ~12 ribu karakter
        let wf = rantai(&["a"]);
        execute_live(&wf, &Rusak(pesan.clone()), "").unwrap();
        let utuh = milik(&wf, 0).iter().any(|e| {
            matches!(&e.kind, LiveKind::StepFinished { status: Status::Failed, output, .. } if *output == pesan)
        });
        assert!(utuh, "pesan error tidak boleh terpotong");
    }

    #[test]
    fn bentuk_json_untuk_ui() {
        let wf = rantai(&["a"]);
        execute_live(&wf, &Fake, "").unwrap();
        let e = milik(&wf, 0).remove(0);
        let json = serde_json::to_value(&e).unwrap();
        assert_eq!(json["kind"], "run_started");
        assert!(json["seq"].is_u64() && json["run_id"].is_string());
        let balik: LiveEvent = serde_json::from_value(json).unwrap();
        assert_eq!(balik.seq, e.seq);
    }
}
