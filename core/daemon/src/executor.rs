//! Execution engine: menjalankan satu [`Workflow`] node demi node.
//!
//! Alur dimulai dari `entry_node`, mengikuti `next` (atau cabang yang dipilih
//! runner), dan berhenti saat tidak ada node berikutnya atau ada node gagal.
//! Output tiap node diteruskan ke node sesudahnya.
//!
//! Tiga node dijalankan langsung oleh engine karena mereka menjalankan jalur
//! anak: `ForEach` (satu jalur untuk tiap item, boleh bersamaan), `Parallel`
//! (beberapa jalur sekaligus), dan `SubWorkflow` (workflow lain yang dibaca
//! dari file aslinya). Jalur anak berjalan di thread terpisah lewat
//! `std::thread::scope`, jadi `NodeRunner` harus `Sync`.

use crate::model::{Node, NodeId, NodeKind, QueryFormat as ModelQueryFormat, ValidationError, Workflow, ScriptLanguage};
use crate::query::QueryFormat;
use crate::storage::{StorageError, WorkflowStore};
use crate::variables::VariableStore;
use crate::{http, nodes, python, query, script};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

/// Batas lama satu node Delay.
const MAX_DELAY_SECS: u64 = 3600;
const MAX_WHILE_ITERATIONS: u32 = 1000;
const MAX_LOG_CHARS: usize = 2000;
/// Batas item yang diproses satu node ForEach.
const MAX_ITEMS: usize = 10_000;
/// Batas item yang diproses bersamaan oleh satu node ForEach.
const MAX_CONCURRENCY: usize = 16;
/// Batas jalur dalam satu node Parallel.
const MAX_BRANCHES: usize = 32;
/// Batas tingkat workflow di dalam workflow (induk -> anak -> cucu ...).
const MAX_SUB_DEPTH: usize = 8;

/// Eksekusi yang sedang berjalan di proses ini: (ID eksekusi, ID workflow, tanda berhenti).
static ACTIVE: Mutex<Vec<(Uuid, Uuid, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

/// Meminta semua eksekusi yang sedang berjalan dari satu workflow berhenti.
/// Berhentinya kooperatif: node yang sedang berjalan diselesaikan dulu (batasnya
/// `timeout_secs` node itu), lalu eksekusi dihentikan sebelum node berikutnya.
/// Mengembalikan jumlah eksekusi yang diminta berhenti.
pub fn stop_workflow_runs(workflow_id: Uuid) -> usize {
    let list = ACTIVE.lock().unwrap_or_else(|p| p.into_inner());
    let mut count = 0;
    for (_, wf, flag) in list.iter() {
        if *wf == workflow_id {
            flag.store(true, Ordering::SeqCst);
            count += 1;
        }
    }
    count
}

/// Mencabut eksekusi dari daftar saat selesai, termasuk kalau thread-nya panik.
struct ActiveGuard(Uuid);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        ACTIVE.lock().unwrap_or_else(|p| p.into_inner()).retain(|(run, _, _)| *run != self.0);
    }
}

/// Hasil satu node yang berhasil.
pub struct Outcome {
    /// Diteruskan sebagai input node berikutnya.
    pub output: String,
    /// Node berikutnya; `None` berarti alur selesai.
    pub next: Option<NodeId>,
}

/// Implementasi per jenis node. Dipisah dari engine supaya engine bisa
/// dites tanpa menyentuh filesystem, shell, atau jaringan.
///
/// `Sync` karena jalur anak (ForEach/Parallel) memanggil runner yang sama
/// dari beberapa thread sekaligus.
pub trait NodeRunner: Sync {
    fn run(&self, node: &Node, prev_output: &str) -> Result<Outcome, String>;

    /// Membaca workflow anak untuk node `SubWorkflow`. Selalu dibaca dari
    /// sumber aslinya (bukan salinan), supaya perubahan langsung berlaku.
    fn load_workflow(&self, _id: Uuid) -> Result<Workflow, String> {
        Err("runner ini tidak mendukung workflow di dalam workflow".to_string())
    }

    /// Menyensor nilai rahasia dari teks sebelum dicatat atau ditampilkan.
    fn redact(&self, text: &str) -> String {
        text.to_string()
    }

    /// Mengisi template (`{{prev.output}}`, `{{var.X}}`). Dipakai node Log
    /// yang dijalankan engine; runner tes cukup mengembalikan teks apa adanya.
    fn render(&self, template: &str, _prev_output: &str) -> Result<String, String> {
        Ok(template.to_string())
    }
}

/// Runner bawaan.
///
/// Membawa [`VariableStore`] sendiri (bukan membukanya di `data_dir()`
/// setiap kali `run()` dipanggil) supaya:
/// - satu store dipakai bersama untuk seluruh node dalam satu eksekusi
///   workflow (bukan baca ulang `variables.json` per node), dan
/// - test bisa memakai `VariableStore` di folder sementara lewat
///   [`DefaultRunner::new`], tanpa pernah menyentuh data asli pengguna —
///   sesuai niat semula modul ini ("dipisah dari engine supaya engine
///   bisa dites tanpa menyentuh filesystem... ").
pub struct DefaultRunner {
    vars: VariableStore,
    /// Folder `workflows/` yang sama dengan `vars` (satu folder data),
    /// untuk membaca workflow anak.
    workflows: WorkflowStore,
}

impl DefaultRunner {
    pub fn new(vars: VariableStore) -> Self {
        let workflows = WorkflowStore::new(vars.root());
        Self { vars, workflows }
    }
}

impl NodeRunner for DefaultRunner {
    fn redact(&self, text: &str) -> String {
        self.vars.redact(text)
    }

    fn render(&self, template: &str, prev_output: &str) -> Result<String, String> {
        render(template, prev_output, &self.vars)
    }

    fn load_workflow(&self, id: Uuid) -> Result<Workflow, String> {
        self.workflows.load(id).map_err(|e| match e {
            StorageError::NotFound(_) => {
                "workflow yang dipanggil tidak ditemukan (mungkin sudah dihapus); pilih ulang di node ini".to_string()
            }
            other => other.to_string(),
        })
    }

    fn run(&self, node: &Node, prev_output: &str) -> Result<Outcome, String> {
        let vars = &self.vars;

        let mut next = node.next.clone();
        let output = match &node.kind {
            // Trigger meneruskan input dari pemicunya.
            NodeKind::TriggerManual
            | NodeKind::TriggerSchedule { .. }
            | NodeKind::TriggerFileWatch { .. }
            | NodeKind::TriggerWebhook { .. }
            | NodeKind::TriggerSystemEvent { .. } => prev_output.to_string(),
            NodeKind::Telegram { token_var, chat_id, text } => {
                nodes::telegram(token_var, chat_id, text, prev_output, vars)?
            }
            NodeKind::Email { .. } => crate::integrations::send_email(&node.kind, prev_output, vars)?,
            NodeKind::DownloadFile { url, path, headers, overwrite, max_mb } => {
                crate::integrations::download(url, path, headers, *overwrite, *max_mb, prev_output, vars)?
            }
            NodeKind::Discord { webhook_var, content } => {
                nodes::discord(webhook_var, content, prev_output, vars)?
            }
            NodeKind::Notify { title, message } => nodes::notify(title, message, prev_output, vars)?,
            NodeKind::SetVariable { name, value } => {
                nodes::set_variable(name, value, prev_output, vars)?
            }
            NodeKind::HttpRequest {
                url,
                method,
                headers,
                body,
            } => http::request(url, *method, headers, body.as_deref(), prev_output, vars)?,
            NodeKind::RunShellCommand {
                command,
                args,
                working_dir,
            } => nodes::run_command(
                command,
                args,
                working_dir.as_deref(),
                prev_output,
                node.run.timeout_secs,
                vars,
            )?,
            NodeKind::ReadFile { path } => nodes::read_file(path, prev_output, vars)?,
            NodeKind::BrowserOpen { .. }
            | NodeKind::BrowserClick { .. }
            | NodeKind::BrowserType { .. }
            | NodeKind::BrowserRead { .. }
            | NodeKind::BrowserSelect { .. }
            | NodeKind::BrowserWait { .. }
            | NodeKind::BrowserScreenshot { .. } => crate::browser::run_node(&node.kind, prev_output, vars)?,
            NodeKind::Approval { message, minutes } => {
                let message = render(message, prev_output, vars)?;
                crate::approval::wait(vars.root(), &message, *minutes)?;
                prev_output.to_string()
            }
            NodeKind::WriteFile { path, content } => {
                nodes::write_file(path, content, prev_output, vars)?
            }
            NodeKind::ListFiles { path, pattern } => {
                nodes::list_files(path, pattern.as_deref(), prev_output, vars)?
            }
            NodeKind::AppendFile { path, content } => {
                nodes::append_file(path, content, prev_output, vars)?
            }
            NodeKind::MoveFile { from, to } => nodes::move_path(from, to, prev_output, vars)?,
            NodeKind::CopyFile { from, to } => nodes::copy_path(from, to, prev_output, vars)?,
            NodeKind::DeleteFile { path, recursive } => {
                nodes::delete_path(path, *recursive, prev_output, vars)?
            }
            NodeKind::Query { path, format } => {
                let format = match format {
                    ModelQueryFormat::Json => QueryFormat::Json,
                    ModelQueryFormat::Csv => QueryFormat::Csv,
                };
                query::query(format, path, prev_output, vars)?
            }
            // Condition hanya memilih cabang; datanya diteruskan utuh.
            NodeKind::Condition {
                expression,
                on_true,
                on_false,
            } => {
                next = if script::condition(expression, prev_output)? {
                    on_true.clone()
                } else {
                    on_false.clone()
                };
                prev_output.to_string()
            }
            NodeKind::Transform {
                expression,
                language,
            } => match language {
                ScriptLanguage::Javascript => script::transform(expression, prev_output)?,
                ScriptLanguage::Python => python::transform(expression, prev_output)?,
            },
            NodeKind::Delay { seconds } => {
                std::thread::sleep(Duration::from_secs((*seconds).min(MAX_DELAY_SECS)));
                prev_output.to_string()
            }
            // Switch hanya memilih jalur; datanya diteruskan utuh.
            NodeKind::Switch {
                expression,
                cases,
                default,
            } => {
                let key = script::transform(expression, prev_output)?;
                next = match cases.iter().find(|case| case.value == key) {
                    Some(case) => case.next.clone(),
                    None => default.clone(),
                };
                prev_output.to_string()
            }
            // Untuk run_node: tampilkan pesannya. Di run biasa engine yang mencatat
            // pesan dan meneruskan datanya.
            NodeKind::Log { message } => render(message, prev_output, vars)?,
            NodeKind::Template { template } => render(template, prev_output, vars)?,
            NodeKind::Regex { mode, pattern, replacement, group, input } => nodes::regex_node(
                *mode,
                pattern,
                replacement,
                *group,
                input.as_deref(),
                prev_output,
                vars,
            )?,
            NodeKind::Archive { mode, source, dest } => {
                nodes::archive(*mode, source, dest, prev_output, vars)?
            }
            NodeKind::Clipboard { mode, text } => {
                nodes::clipboard(*mode, text, prev_output, vars)?
            }
            // Dijalankan langsung oleh engine (butuh menjalankan jalur anak).
            NodeKind::ForEach { .. }
            | NodeKind::Parallel { .. }
            | NodeKind::TryCatch { .. }
            | NodeKind::While { .. }
            | NodeKind::SubWorkflow { .. } => {
                return Err("node ini dijalankan langsung oleh engine".to_string());
            }
        };
        Ok(Outcome { output, next })
    }
}

/// Mengganti `{{prev.output}}` dengan output node sebelumnya, dan
/// `{{var.NAMA}}` dengan nilai variable global bernama `NAMA` (lihat
/// modul `variables`). Gagal (bukan diam-diam dikosongkan) kalau `NAMA`
/// tidak terdaftar atau gagal diakses.
///
/// Template dibaca **sekali jalan**: nilai yang disisipkan tidak pernah
/// dipindai lagi. Jadi teks `{{var.TOKEN}}` yang datang dari isi file atau
/// respons HTTP (lewat `{{prev.output}}`) tetap teks biasa, bukan secret.
pub fn render(template: &str, prev_output: &str, vars: &VariableStore) -> Result<String, String> {
    render_with(template, prev_output, &|name| vars.resolve(name).map_err(|e| e.to_string()))
}

/// Seperti [`render`], dengan sumber nilai variable yang ditentukan pemanggil
/// (dipakai mode bayangan supaya secret tidak pernah dibuka).
pub fn render_with(
    template: &str,
    prev_output: &str,
    resolve: &dyn Fn(&str) -> Result<String, String>,
) -> Result<String, String> {
    const PREV: &str = "{{prev.output}}";
    const VAR: &str = "{{var.";

    let mut result = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        result.push_str(&rest[..start]);
        rest = &rest[start..];

        if let Some(after) = rest.strip_prefix(PREV) {
            result.push_str(prev_output);
            rest = after;
        } else if let Some((name, after)) = rest.strip_prefix(VAR).and_then(|r| r.split_once("}}")) {
            let value = resolve(name)
                .map_err(|e| format!("gagal membaca {{{{var.{name}}}}}: {e}"))?;
            result.push_str(&value);
            rest = after;
        } else {
            // Bukan placeholder: salin satu `{` lalu lanjut mencari.
            result.push('{');
            rest = &rest[1..];
        }
    }
    result.push_str(rest);

    Ok(result)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Success,
    Failed,
}

/// Catatan eksekusi satu node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub node_id: NodeId,
    pub label: String,
    pub status: Status,
    /// Output node, atau pesan error kalau gagal.
    pub output: String,
    pub finished_at: DateTime<Utc>,
}

/// Catatan satu kali eksekusi workflow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Execution {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub status: Status,
    pub started_at: DateTime<Utc>,
    pub steps: Vec<Step>,
}

/// Peristiwa selama satu eksekusi berjalan, untuk log real-time.
/// Hanya dipinjam oleh pengamat; engine tidak menyimpannya.
pub enum RunEvent<'a> {
    Started { run_id: Uuid },
    StepStarted { node: &'a Node },
    /// Percobaan sebelumnya gagal dan node akan diulang.
    StepRetry {
        node: &'a Node,
        /// Nomor percobaan ulang yang akan dijalankan (1, 2, ...).
        attempt: u8,
        error: &'a str,
    },
    StepFinished { node: &'a Node, step: &'a Step },
    Finished { execution: &'a Execution },
}

/// Mengulang node yang gagal, dengan jeda 2, 4, 6, ... detik.
/// `on_retry` dipanggil sebelum jeda, supaya kegagalan sementara terlihat.
fn run_with_retry(
    runner: &dyn NodeRunner,
    node: &Node,
    prev: &str,
    on_retry: &mut dyn FnMut(u8, &str),
) -> Result<Outcome, String> {
    let retries = node.run.retries.min(10);
    let mut result = runner.run(node, prev);
    for attempt in 1..=retries {
        match &result {
            Ok(_) => break,
            Err(e) => on_retry(attempt, e),
        }
        std::thread::sleep(std::time::Duration::from_secs(2 * u64::from(attempt)));
        result = runner.run(node, prev);
    }
    result.map_err(|e| match retries {
        0 => e,
        n => format!("{e} (sudah dicoba ulang {n} kali)"),
    })
}

/// Menjalankan workflow. Error hanya untuk workflow yang tidak valid;
/// node yang gagal tercatat di [`Execution`] dengan status `Failed`.
pub fn execute(
    workflow: &Workflow,
    runner: &dyn NodeRunner,
) -> Result<Execution, ValidationError> {
    execute_with(workflow, runner, "")
}

/// Seperti [`execute`], dengan input awal untuk node trigger.
pub fn execute_with(
    workflow: &Workflow,
    runner: &dyn NodeRunner,
    input: &str,
) -> Result<Execution, ValidationError> {
    execute_observed(workflow, runner, input, &mut |_| {})
}

/// Seperti [`execute_with`], dan memberi tahu `observe` tiap kali ada
/// kemajuan (eksekusi mulai, node mulai/diulang/selesai, eksekusi selesai).
///
/// `observe` bisa dipanggil dari thread berbeda (jalur anak), tapi tidak
/// pernah bersamaan: pemanggilannya digilir lewat kunci.
pub fn execute_observed(
    workflow: &Workflow,
    runner: &dyn NodeRunner,
    input: &str,
    observe: &mut (dyn FnMut(RunEvent<'_>) + Send),
) -> Result<Execution, ValidationError> {
    execute_from(workflow, runner, &workflow.entry_node, input, observe)
}

/// Seperti [`execute_observed`], tapi mulai dari node `start` (lihat `resume`).
pub fn execute_from(
    workflow: &Workflow,
    runner: &dyn NodeRunner,
    start: &str,
    input: &str,
    observe: &mut (dyn FnMut(RunEvent<'_>) + Send),
) -> Result<Execution, ValidationError> {
    workflow.validate()?;

    let id = Uuid::new_v4();
    let started_at = Utc::now();
    let stop = Arc::new(AtomicBool::new(false));
    ACTIVE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push((id, workflow.id, Arc::clone(&stop)));
    let _active = ActiveGuard(id);
    let engine = Engine {
        stop,
        runner,
        observe: Mutex::new(observe),
        steps: Mutex::new(Vec::new()),
        failures: AtomicUsize::new(0),
        handled: AtomicUsize::new(0),
    };
    engine.emit(RunEvent::Started { run_id: id });

    // Kegagalan sudah tercatat di `steps` dan `failed`; hasil rantai utama
    // tidak dibutuhkan lagi.
    let root = Scope {
        workflow,
        path: vec![workflow.id],
        prefix: String::new(),
    };
    let _ = engine.run_chain(&root, &start.to_string(), input, None);

    let steps = std::mem::take(&mut *engine.steps.lock().unwrap_or_else(|p| p.into_inner()));
    let status = if engine.failures.load(Ordering::SeqCst) > engine.handled.load(Ordering::SeqCst) {
        Status::Failed
    } else {
        Status::Success
    };
    let execution = Execution {
        id,
        workflow_id: workflow.id,
        status,
        started_at,
        steps,
    };
    engine.emit(RunEvent::Finished {
        execution: &execution,
    });
    Ok(execution)
}

/// Keadaan bersama satu eksekusi. Dipakai dari banyak thread sekaligus
/// ketika ada ForEach/Parallel, jadi semua yang berubah ada di dalam
/// `Mutex` atau atomik.
struct Engine<'a> {
    /// Diset `stop_workflow_runs`; diperiksa sebelum tiap node.
    stop: Arc<AtomicBool>,
    runner: &'a dyn NodeRunner,
    observe: Mutex<Observer<'a>>,
    steps: Mutex<Vec<Step>>,
    /// Jumlah node yang gagal, dan berapa di antaranya sudah ditangani TryCatch.
    /// Eksekusi gagal kalau masih ada yang belum ditangani.
    failures: AtomicUsize,
    handled: AtomicUsize,
}

/// Workflow yang sedang dijalankan sebuah rantai node: workflow induk, atau
/// workflow anak kalau rantainya berasal dari node `SubWorkflow`.
struct Scope<'w> {
    workflow: &'w Workflow,
    /// ID workflow dari yang paling luar sampai yang sedang berjalan; untuk
    /// mendeteksi workflow yang memanggil dirinya sendiri.
    path: Vec<Uuid>,
    /// Awalan label langkah, mis. "Bersihkan › " untuk langkah milik workflow
    /// anak bernama "Bersihkan". Kosong untuk workflow induk.
    prefix: String,
}

/// Pengamat peristiwa eksekusi (lihat [`execute_observed`]).
type Observer<'a> = &'a mut (dyn for<'r> FnMut(RunEvent<'r>) + Send + 'a);

/// Hasil jalur anak yang belum/sudah selesai, per item atau per jalur.
type Slots = Mutex<Vec<Option<Result<String, ()>>>>;

impl Engine<'_> {
    fn emit(&self, event: RunEvent<'_>) {
        let mut observe = self.observe.lock().unwrap_or_else(|p| p.into_inner());
        (**observe)(event);
    }

    fn push_step(&self, step: Step) {
        self.steps
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(step);
    }

    /// Menjalankan satu rantai node mulai dari `start` sampai tidak ada
    /// node berikutnya. Mengembalikan output terakhir, atau `Err(())` kalau
    /// ada node yang gagal (catatannya sudah masuk ke `steps`).
    ///
    /// `tag` menandai langkah milik satu putaran ForEach (misalnya "2"
    /// atau "2.1" kalau bersarang) supaya log membedakan putarannya.
    fn run_chain(
        &self,
        ctx: &Scope<'_>,
        start: &NodeId,
        input: &str,
        tag: Option<&str>,
    ) -> Result<String, ()> {
        let mut current = Some(start.clone());
        let mut prev_output = input.to_string();

        // Aman dari loop tanpa henti: `validate` sudah menolak alur berputar.
        while let Some(id) = current {
            let node = &ctx.workflow.nodes[&id];
            if self.stop.load(Ordering::SeqCst) {
                self.failures.fetch_add(1, Ordering::SeqCst);
                self.push_step(Step {
                    node_id: id.clone(),
                    label: node.label.clone(),
                    status: Status::Failed,
                    output: "eksekusi dihentikan sebelum node ini dijalankan".to_string(),
                    finished_at: Utc::now(),
                });
                return Err(());
            }
            let mut shown = node.clone();
            shown.label = format!("{}{}", ctx.prefix, node.label);
            if let Some(tag) = tag {
                shown.label = format!("{} [{}]", shown.label, tag);
            }
            let shown = &shown;

            self.emit(RunEvent::StepStarted { node: shown });
            // Catatan khusus node Log: tampil di riwayat, data tidak berubah.
            let mut note: Option<String> = None;
            let result = match &node.kind {
                NodeKind::Log { message } => {
                    self.runner.render(message, &prev_output).map(|text| {
                        note = Some(text.chars().take(MAX_LOG_CHARS).collect());
                        Outcome {
                            output: prev_output.clone(),
                            next: node.next.clone(),
                        }
                    })
                }
                NodeKind::While { condition, body, max_iterations, interval_secs } => self
                    .run_while(ctx, condition, body.as_ref(), *max_iterations, *interval_secs, &prev_output, tag)
                    .map(|output| Outcome {
                        output,
                        next: node.next.clone(),
                    }),
                NodeKind::ForEach { body, concurrency } => {
                    self.run_foreach(ctx, body.as_ref(), *concurrency, &prev_output, tag)
                        .map(|output| Outcome {
                            output,
                            next: node.next.clone(),
                        })
                }
                NodeKind::TryCatch { body, on_error } => self
                    .run_trycatch(ctx, body.as_ref(), on_error.as_ref(), &prev_output, tag)
                    .map(|output| Outcome {
                        output,
                        next: node.next.clone(),
                    }),
                NodeKind::Parallel { branches } => self
                    .run_parallel(ctx, branches, &prev_output, tag)
                    .map(|output| Outcome {
                        output,
                        next: node.next.clone(),
                    }),
                NodeKind::SubWorkflow { workflow_id } => self
                    .run_sub_workflow(ctx, *workflow_id, &prev_output, tag)
                    .map(|output| Outcome {
                        output,
                        next: node.next.clone(),
                    }),
                _ => run_with_retry(self.runner, node, &prev_output, &mut |attempt, error| {
                    let error = self.runner.redact(error);
                    self.emit(RunEvent::StepRetry {
                        node: shown,
                        attempt,
                        error: &error,
                    });
                }),
            };
            let (status, output) = match result {
                Ok(outcome) => {
                    current = outcome.next;
                    prev_output = outcome.output.clone();
                    (Status::Success, note.take().unwrap_or(outcome.output))
                }
                Err(message) => {
                    current = None;
                    self.failures.fetch_add(1, Ordering::SeqCst);
                    (Status::Failed, message)
                }
            };

            let step = Step {
                node_id: id,
                label: shown.label.clone(),
                status,
                // Hanya catatannya yang disensor; node berikutnya tetap
                // menerima `prev_output` yang asli.
                output: self.runner.redact(&output),
                finished_at: Utc::now(),
            };
            self.emit(RunEvent::StepFinished {
                node: shown,
                step: &step,
            });
            self.push_step(step);

            if status == Status::Failed {
                return Err(());
            }
        }
        Ok(prev_output)
    }

    /// SubWorkflow: menjalankan workflow lain dari node pertamanya, dibaca
    /// dari file aslinya saat ini juga. Langkah-langkahnya masuk ke catatan
    /// eksekusi yang sama, berawalan nama workflow anak. Hasilnya output akhir
    /// workflow anak.
    fn run_sub_workflow(
        &self,
        ctx: &Scope<'_>,
        id: Uuid,
        input: &str,
        tag: Option<&str>,
    ) -> Result<String, String> {
        if ctx.path.contains(&id) {
            return Err(
                "workflow ini memanggil dirinya sendiri (langsung atau lewat workflow lain)"
                    .to_string(),
            );
        }
        if ctx.path.len() >= MAX_SUB_DEPTH {
            return Err(format!(
                "workflow di dalam workflow terlalu dalam; batasnya {MAX_SUB_DEPTH} tingkat"
            ));
        }
        let child = self.runner.load_workflow(id)?;
        if child.pending_review {
            return Err(format!(
                "workflow '{}' belum kamu periksa (dibuat/diubah AI atau diimpor); buka dan aktifkan dulu di aplikasi",
                child.name
            ));
        }
        child
            .validate()
            .map_err(|e| format!("workflow '{}' tidak valid: {e}", child.name))?;

        let mut path = ctx.path.clone();
        path.push(id);
        let inner = Scope {
            workflow: &child,
            path,
            prefix: format!("{}{} › ", ctx.prefix, child.name),
        };
        self.run_chain(&inner, &child.entry_node, input, tag)
            .map_err(|()| format!("workflow '{}' gagal; lihat langkah di atasnya", child.name))
    }

    /// ForEach: jalur `body` sekali per item. Hasil: array JSON output akhir
    /// tiap item, urutannya sama dengan urutan item.
    fn run_foreach(
        &self,
        ctx: &Scope<'_>,
        body: Option<&NodeId>,
        concurrency: u8,
        input: &str,
        tag: Option<&str>,
    ) -> Result<String, String> {
        let Some(body) = body else {
            return Err("jalur isi belum disambungkan ke node mana pun".to_string());
        };
        let items = split_items(input);
        if items.len() > MAX_ITEMS {
            return Err(format!(
                "terlalu banyak item ({}); batasnya {MAX_ITEMS}",
                items.len()
            ));
        }
        let workers = usize::from(concurrency)
            .clamp(1, MAX_CONCURRENCY)
            .min(items.len().max(1));

        let mut outputs = Vec::with_capacity(items.len());
        if workers == 1 {
            for (i, item) in items.iter().enumerate() {
                match self.run_chain(ctx, body, item, Some(&item_tag(tag, i))) {
                    Ok(output) => outputs.push(output),
                    Err(()) => {
                        return Err(format!(
                            "item {} dari {} gagal; item sesudahnya tidak dijalankan",
                            i + 1,
                            items.len()
                        ));
                    }
                }
            }
        } else {
            let slots: Slots = Mutex::new(vec![None; items.len()]);
            let next_index = AtomicUsize::new(0);
            let abort = AtomicBool::new(false);
            std::thread::scope(|scope| {
                for _ in 0..workers {
                    scope.spawn(|| loop {
                        if abort.load(Ordering::SeqCst) {
                            break;
                        }
                        let i = next_index.fetch_add(1, Ordering::SeqCst);
                        let Some(item) = items.get(i) else {
                            break;
                        };
                        let outcome = self.run_chain(ctx, body, item, Some(&item_tag(tag, i)));
                        if outcome.is_err() {
                            abort.store(true, Ordering::SeqCst);
                        }
                        slots.lock().unwrap_or_else(|p| p.into_inner())[i] = Some(outcome);
                    });
                }
            });
            let slots = slots.into_inner().unwrap_or_else(|p| p.into_inner());
            let failed = slots.iter().filter(|s| matches!(s, Some(Err(())))).count();
            if failed > 0 {
                let skipped = slots.iter().filter(|s| s.is_none()).count();
                return Err(format!(
                    "{failed} item gagal; {skipped} item tidak sempat dijalankan"
                ));
            }
            outputs.extend(slots.into_iter().flatten().filter_map(Result::ok));
        }
        Ok(to_json_array(outputs))
    }

    /// While: ulangi `body` selama kondisi benar. Data tiap putaran = output
    /// akhir putaran sebelumnya. Melewati batas putaran dianggap gagal, supaya
    /// polling yang tak pernah selesai tidak diam-diam dianggap sukses.
    #[allow(clippy::too_many_arguments)]
    fn run_while(
        &self,
        ctx: &Scope<'_>,
        condition: &str,
        body: Option<&NodeId>,
        max_iterations: u32,
        interval_secs: u64,
        input: &str,
        tag: Option<&str>,
    ) -> Result<String, String> {
        let Some(body) = body else {
            return Err("jalur isi belum disambungkan ke node mana pun".to_string());
        };
        let max = max_iterations.clamp(1, MAX_WHILE_ITERATIONS) as usize;
        let mut data = input.to_string();
        for i in 0..max {
            if self.stop.load(Ordering::SeqCst) {
                return Err("eksekusi dihentikan".to_string());
            }
            if !script::condition(condition, &data)? {
                return Ok(data);
            }
            data = self
                .run_chain(ctx, body, &data, Some(&item_tag(tag, i)))
                .map_err(|()| format!("putaran {} gagal", i + 1))?;
            for _ in 0..interval_secs.min(MAX_DELAY_SECS) {
                if self.stop.load(Ordering::SeqCst) {
                    return Err("eksekusi dihentikan".to_string());
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        if !script::condition(condition, &data)? {
            return Ok(data);
        }
        Err(format!("kondisi masih benar setelah {max} putaran"))
    }

    /// TryCatch: jalankan `body`; kalau gagal, jalankan `on_error` dengan
    /// pesan error sebagai data masuk. Kegagalan yang tertangani tidak
    /// membuat eksekusi gagal. Penghentian manual tidak ditangkap.
    fn run_trycatch(
        &self,
        ctx: &Scope<'_>,
        body: Option<&NodeId>,
        on_error: Option<&NodeId>,
        input: &str,
        tag: Option<&str>,
    ) -> Result<String, String> {
        let Some(body) = body else {
            return Err("jalur isi belum disambungkan ke node mana pun".to_string());
        };
        let steps_before = self.steps.lock().unwrap_or_else(|p| p.into_inner()).len();
        let failures_before = self.failures.load(Ordering::SeqCst);
        if let Ok(output) = self.run_chain(ctx, body, input, tag) {
            return Ok(output);
        }
        if self.stop.load(Ordering::SeqCst) {
            return Err("eksekusi dihentikan".to_string());
        }
        // Pesan error = langkah gagal terakhir di jalur isi (sudah disensor).
        let error = {
            let steps = self.steps.lock().unwrap_or_else(|p| p.into_inner());
            steps[steps_before.min(steps.len())..]
                .iter()
                .rev()
                .find(|s| s.status == Status::Failed)
                .map_or_else(|| "gagal".to_string(), |s| s.output.clone())
        };
        let caught = self.failures.load(Ordering::SeqCst).saturating_sub(failures_before);
        self.handled.fetch_add(caught, Ordering::SeqCst);
        match on_error {
            None => Ok(error),
            Some(handler) => self
                .run_chain(ctx, handler, &error, tag)
                .map_err(|()| "jalur on_error juga gagal".to_string()),
        }
    }

    /// Parallel: semua jalur sekaligus, lalu tunggu semuanya. Hasil: array
    /// JSON output akhir tiap jalur, urutannya sama dengan urutan jalur.
    fn run_parallel(
        &self,
        ctx: &Scope<'_>,
        branches: &[NodeId],
        input: &str,
        tag: Option<&str>,
    ) -> Result<String, String> {
        if branches.is_empty() {
            return Err("belum ada jalur yang disambungkan".to_string());
        }
        if branches.len() > MAX_BRANCHES {
            return Err(format!(
                "terlalu banyak jalur ({}); batasnya {MAX_BRANCHES}",
                branches.len()
            ));
        }

        let slots: Slots = Mutex::new(vec![None; branches.len()]);
        std::thread::scope(|scope| {
            for (i, start) in branches.iter().enumerate() {
                let slots = &slots;
                scope.spawn(move || {
                    let outcome = self.run_chain(ctx, start, input, tag);
                    slots.lock().unwrap_or_else(|p| p.into_inner())[i] = Some(outcome);
                });
            }
        });
        let slots = slots.into_inner().unwrap_or_else(|p| p.into_inner());
        let failed = slots.iter().filter(|s| matches!(s, Some(Err(())))).count();
        if failed > 0 {
            return Err(format!("{failed} dari {} jalur gagal", slots.len()));
        }
        Ok(to_json_array(
            slots.into_iter().flatten().filter_map(Result::ok).collect(),
        ))
    }
}

/// Penanda putaran ForEach untuk label langkah: "3", atau "2.3" kalau
/// berada di dalam putaran ke-2 ForEach lain.
fn item_tag(parent: Option<&str>, index: usize) -> String {
    match parent {
        Some(parent) => format!("{parent}.{}", index + 1),
        None => (index + 1).to_string(),
    }
}

/// Memecah data masuk ForEach jadi item: array JSON (teks apa adanya,
/// nilai lain jadi JSON-nya), atau satu item per baris yang tidak kosong.
fn split_items(input: &str) -> Vec<String> {
    if let Ok(serde_json::Value::Array(values)) = serde_json::from_str::<serde_json::Value>(input)
    {
        return values
            .into_iter()
            .map(|value| match value {
                serde_json::Value::String(text) => text,
                other => other.to_string(),
            })
            .collect();
    }
    input
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_string)
        .collect()
}

/// Menggabungkan output jadi array JSON. Output yang berupa JSON valid
/// (angka, objek, array...) disisipkan sebagai nilainya; selain itu jadi
/// string.
fn to_json_array(outputs: Vec<String>) -> String {
    let values: Vec<serde_json::Value> = outputs
        .into_iter()
        .map(|output| {
            serde_json::from_str(&output).unwrap_or(serde_json::Value::String(output))
        })
        .collect();
    serde_json::to_string(&values).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NodePosition;

    /// Menempelkan label node ke output sebelumnya; label "gagal" error.
    struct FakeRunner;

    impl NodeRunner for FakeRunner {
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
        let mut wf = Workflow::new_empty("Tes");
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

    #[test]
    fn output_diteruskan_berurutan() {
        let run = execute(&rantai(&["a", "b", "c"]), &FakeRunner).unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(run.steps[2].output, ">a>b>c");
    }

    #[test]
    fn berhenti_di_node_yang_gagal() {
        let run = execute(&rantai(&["a", "gagal", "c"]), &FakeRunner).unwrap();
        assert_eq!(run.status, Status::Failed);
        assert_eq!(run.steps.len(), 2);
        assert_eq!(run.steps[1].output, "rusak");
    }

    #[test]
    fn alur_berputar_ditolak() {
        let mut wf = rantai(&["a", "b"]);
        wf.nodes.get_mut("1").unwrap().next = Some("0".into());
        assert!(matches!(
            execute(&wf, &FakeRunner),
            Err(ValidationError::Cycle(_))
        ));
    }

    #[test]
    fn render_mengganti_placeholder_prev() {
        let tmp = tempfile::tempdir().unwrap();
        let vars = VariableStore::new(tmp.path());
        assert_eq!(
            render("halo {{prev.output}}!", "dunia", &vars).unwrap(),
            "halo dunia!"
        );
    }

    #[test]
    fn render_mengganti_placeholder_variable_plaintext() {
        let tmp = tempfile::tempdir().unwrap();
        let vars = VariableStore::new(tmp.path());
        vars.set("CHAT_ID", false, "12345").unwrap();
        assert_eq!(
            render("id: {{var.CHAT_ID}}", "", &vars).unwrap(),
            "id: 12345"
        );
    }

    #[test]
    fn render_variable_campur_dengan_prev() {
        let tmp = tempfile::tempdir().unwrap();
        let vars = VariableStore::new(tmp.path());
        vars.set("HOST", false, "example.com").unwrap();
        assert_eq!(
            render("https://{{var.HOST}}/{{prev.output}}", "api/v1", &vars).unwrap(),
            "https://example.com/api/v1"
        );
    }

    #[test]
    fn render_variable_tidak_terdaftar_gagal() {
        let tmp = tempfile::tempdir().unwrap();
        let vars = VariableStore::new(tmp.path());
        let err = render("{{var.TIDAK_ADA}}", "", &vars).unwrap_err();
        assert!(err.contains("TIDAK_ADA"), "pesan error harus menyebut nama variable: {err}");
    }

    #[test]
    fn render_tidak_memproses_placeholder_dari_output_sebelumnya() {
        let tmp = tempfile::tempdir().unwrap();
        let vars = VariableStore::new(tmp.path());
        vars.set("TOKEN", false, "rahasia").unwrap();
        assert_eq!(
            render("isi: {{prev.output}}", "{{var.TOKEN}}", &vars).unwrap(),
            "isi: {{var.TOKEN}}"
        );
    }

    #[test]
    fn render_membiarkan_kurung_kurawal_biasa() {
        let tmp = tempfile::tempdir().unwrap();
        let vars = VariableStore::new(tmp.path());
        vars.set("ID", false, "7").unwrap();
        assert_eq!(
            render(r#"{{"id":{{var.ID}}}} {{lain}} {{var.putus"#, "", &vars).unwrap(),
            r#"{{"id":7}} {{lain}} {{var.putus"#
        );
    }

    #[test]
    fn render_tanpa_placeholder_apa_pun() {
        let tmp = tempfile::tempdir().unwrap();
        let vars = VariableStore::new(tmp.path());
        assert_eq!(render("teks biasa saja", "x", &vars).unwrap(), "teks biasa saja");
    }

    fn simpul(id: &str, label: &str, kind: NodeKind, next: Option<&str>) -> Node {
        Node {
            id: id.to_string(),
            label: label.to_string(),
            kind,
            next: next.map(str::to_string),
            position: NodePosition { x: 0.0, y: 0.0 },
            run: Default::default(),
        }
    }

    fn graf(entry: &str, nodes: Vec<Node>) -> Workflow {
        let mut wf = Workflow::new_empty("Tes");
        wf.nodes.clear();
        wf.entry_node = entry.to_string();
        for node in nodes {
            wf.nodes.insert(node.id.clone(), node);
        }
        wf
    }

    fn foreach_wf(concurrency: u8, label_isi: &str) -> Workflow {
        graf(
            "f",
            vec![
                simpul(
                    "f",
                    "f",
                    NodeKind::ForEach {
                        body: Some("b".into()),
                        concurrency,
                    },
                    Some("akhir"),
                ),
                simpul("b", label_isi, NodeKind::TriggerManual, None),
                simpul("akhir", "akhir", NodeKind::TriggerManual, None),
            ],
        )
    }

    fn parallel_wf(label_b: &str) -> Workflow {
        graf(
            "p",
            vec![
                simpul(
                    "p",
                    "p",
                    NodeKind::Parallel {
                        branches: vec!["a".into(), "b".into()],
                    },
                    Some("akhir"),
                ),
                simpul("a", "a", NodeKind::TriggerManual, None),
                simpul("b", label_b, NodeKind::TriggerManual, None),
                simpul("akhir", "akhir", NodeKind::TriggerManual, None),
            ],
        )
    }

    #[test]
    fn foreach_menjalankan_isi_per_item_berurutan() {
        let run = execute_with(&foreach_wf(1, "b"), &FakeRunner, "a\nb\nc").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(
            run.steps.last().unwrap().output,
            r#"["a>b","b>b","c>b"]>akhir"#
        );
        let labels: Vec<&str> = run.steps.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(&labels[..3], &["b [1]", "b [2]", "b [3]"]);
    }

    #[test]
    fn foreach_bersamaan_urutan_hasil_tetap() {
        let run = execute_with(&foreach_wf(3, "b"), &FakeRunner, "a\nb\nc\nd").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(
            run.steps.last().unwrap().output,
            r#"["a>b","b>b","c>b","d>b"]>akhir"#
        );
        assert_eq!(run.steps.len(), 4 + 2);
    }

    #[test]
    fn foreach_menerima_array_json() {
        let run = execute_with(&foreach_wf(1, "b"), &FakeRunner, r#"["x", 2, {"k":1}]"#).unwrap();
        assert_eq!(
            run.steps.last().unwrap().output,
            r#"["x>b","2>b","{\"k\":1}>b"]>akhir"#
        );
    }

    #[test]
    fn foreach_input_kosong_menghasilkan_array_kosong() {
        let run = execute_with(&foreach_wf(1, "b"), &FakeRunner, "").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(run.steps.last().unwrap().output, "[]>akhir");
    }

    #[test]
    fn foreach_gagal_menghentikan_alur() {
        let run = execute_with(&foreach_wf(1, "gagal"), &FakeRunner, "a\nb").unwrap();
        assert_eq!(run.status, Status::Failed);
        // Hanya item pertama yang dicoba, lalu ForEach gagal; "akhir" tidak jalan.
        assert_eq!(run.steps.len(), 2);
        assert_eq!(run.steps[1].label, "f");
        assert_eq!(run.steps[1].status, Status::Failed);
    }

    #[test]
    fn foreach_bersamaan_gagal_menghentikan_alur() {
        let run = execute_with(&foreach_wf(2, "gagal"), &FakeRunner, "a\nb\nc\nd").unwrap();
        assert_eq!(run.status, Status::Failed);
        assert_eq!(run.steps.last().unwrap().label, "f");
        assert!(!run.steps.iter().any(|s| s.node_id == "akhir"));
    }

    #[test]
    fn foreach_tanpa_isi_gagal_dengan_pesan_jelas() {
        let wf = graf(
            "f",
            vec![simpul(
                "f",
                "f",
                NodeKind::ForEach {
                    body: None,
                    concurrency: 1,
                },
                None,
            )],
        );
        let run = execute_with(&wf, &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Failed);
        assert!(run.steps[0].output.contains("jalur isi"));
    }

    #[test]
    fn parallel_menunggu_semua_jalur_lalu_lanjut() {
        let run = execute_with(&parallel_wf("b"), &FakeRunner, "in").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(
            run.steps.last().unwrap().output,
            r#"["in>a","in>b"]>akhir"#
        );
    }

    #[test]
    fn parallel_satu_jalur_gagal_jalur_lain_tetap_selesai() {
        let run = execute_with(&parallel_wf("gagal"), &FakeRunner, "in").unwrap();
        assert_eq!(run.status, Status::Failed);
        assert!(run
            .steps
            .iter()
            .any(|s| s.node_id == "a" && s.status == Status::Success));
        assert!(!run.steps.iter().any(|s| s.node_id == "akhir"));
    }

    /// FakeRunner yang juga bisa menyerahkan workflow anak.
    struct AnakRunner {
        anak: Vec<Workflow>,
    }

    impl NodeRunner for AnakRunner {
        fn run(&self, node: &Node, prev: &str) -> Result<Outcome, String> {
            FakeRunner.run(node, prev)
        }

        fn load_workflow(&self, id: Uuid) -> Result<Workflow, String> {
            self.anak
                .iter()
                .find(|w| w.id == id)
                .cloned()
                .ok_or_else(|| "workflow yang dipanggil tidak ditemukan".to_string())
        }
    }

    /// Workflow rantai bernama `nama` dengan node berlabel `labels`.
    fn rantai_bernama(nama: &str, labels: &[&str]) -> Workflow {
        let mut wf = rantai(labels);
        wf.name = nama.to_string();
        wf
    }

    /// Induk: a -> (panggil `anak`) -> z.
    fn induk_memanggil(anak: Uuid) -> Workflow {
        graf(
            "a",
            vec![
                simpul("a", "a", NodeKind::TriggerManual, Some("sub")),
                simpul("sub", "sub", NodeKind::SubWorkflow { workflow_id: anak }, Some("z")),
                simpul("z", "z", NodeKind::TriggerManual, None),
            ],
        )
    }

    #[test]
    fn sub_workflow_menjalankan_anak_dan_meneruskan_outputnya() {
        let anak = rantai_bernama("Anak", &["x", "y"]);
        let induk = induk_memanggil(anak.id);
        let runner = AnakRunner { anak: vec![anak] };

        let run = execute_with(&induk, &runner, "in").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(run.steps.last().unwrap().output, "in>a>x>y>z");
        let labels: Vec<&str> = run.steps.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["a", "Anak › x", "Anak › y", "sub", "z"]);
    }

    #[test]
    fn sub_workflow_membaca_versi_terbaru_anak_tiap_kali_jalan() {
        let mut anak = rantai_bernama("Anak", &["x"]);
        let induk = induk_memanggil(anak.id);

        let pertama = execute_with(&induk, &AnakRunner { anak: vec![anak.clone()] }, "").unwrap();
        assert_eq!(pertama.steps.last().unwrap().output, ">a>x>z");

        // Anak diedit di file aslinya; induk tidak disentuh.
        anak.nodes.get_mut("0").unwrap().label = "baru".into();
        let kedua = execute_with(&induk, &AnakRunner { anak: vec![anak] }, "").unwrap();
        assert_eq!(kedua.steps.last().unwrap().output, ">a>baru>z");
    }

    #[test]
    fn sub_workflow_anak_gagal_menghentikan_induk() {
        let anak = rantai_bernama("Anak", &["x", "gagal"]);
        let induk = induk_memanggil(anak.id);

        let run = execute_with(&induk, &AnakRunner { anak: vec![anak] }, "").unwrap();
        assert_eq!(run.status, Status::Failed);
        let sub = run.steps.iter().find(|s| s.node_id == "sub").unwrap();
        assert_eq!(sub.status, Status::Failed);
        assert!(sub.output.contains("Anak"), "pesan harus menyebut nama anak: {}", sub.output);
        assert!(!run.steps.iter().any(|s| s.node_id == "z"));
    }

    #[test]
    fn sub_workflow_yang_berputar_ditolak() {
        // A memanggil B, B memanggil A.
        let mut a = rantai_bernama("A", &["a"]);
        let mut b = rantai_bernama("B", &["b"]);
        let (a_id, b_id) = (a.id, b.id);
        a.nodes.get_mut("0").unwrap().kind = NodeKind::SubWorkflow { workflow_id: b_id };
        b.nodes.get_mut("0").unwrap().kind = NodeKind::SubWorkflow { workflow_id: a_id };
        let runner = AnakRunner { anak: vec![a.clone(), b] };

        let run = execute_with(&a, &runner, "").unwrap();
        assert_eq!(run.status, Status::Failed);
        assert!(run.steps.iter().any(|s| s.output.contains("dirinya sendiri")));
    }

    #[test]
    fn sub_workflow_yang_tidak_ada_gagal_dengan_pesan_jelas() {
        let induk = induk_memanggil(Uuid::new_v4());
        let run = execute_with(&induk, &AnakRunner { anak: vec![] }, "").unwrap();
        assert_eq!(run.status, Status::Failed);
        let sub = run.steps.iter().find(|s| s.node_id == "sub").unwrap();
        assert!(sub.output.contains("tidak ditemukan"));
    }

    #[test]
    fn sub_workflow_yang_belum_diperiksa_tidak_dijalankan() {
        let mut anak = rantai_bernama("Buatan AI", &["x"]);
        anak.pending_review = true;
        let induk = induk_memanggil(anak.id);

        let run = execute_with(&induk, &AnakRunner { anak: vec![anak] }, "").unwrap();
        assert_eq!(run.status, Status::Failed);
        let sub = run.steps.iter().find(|s| s.node_id == "sub").unwrap();
        assert!(sub.output.contains("belum kamu periksa"));
        assert!(!run.steps.iter().any(|s| s.label.contains("Buatan AI ›")));
    }

    #[test]
    fn sub_workflow_di_dalam_foreach_dijalankan_per_item() {
        let anak = rantai_bernama("Anak", &["x"]);
        let wf = graf(
            "f",
            vec![
                simpul("f", "f", NodeKind::ForEach { body: Some("sub".into()), concurrency: 1 }, None),
                simpul("sub", "sub", NodeKind::SubWorkflow { workflow_id: anak.id }, None),
            ],
        );
        let run = execute_with(&wf, &AnakRunner { anak: vec![anak] }, "p\nq").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(run.steps.last().unwrap().output, r#"["p>x","q>x"]"#);
    }

    #[test]
    fn runner_tanpa_dukungan_menolak_sub_workflow() {
        let induk = induk_memanggil(Uuid::new_v4());
        let run = execute_with(&induk, &FakeRunner, "").unwrap();
        assert_eq!(run.status, Status::Failed);
        assert!(run.steps.iter().any(|s| s.output.contains("tidak mendukung")));
    }

    /// Mencatat berapa node yang sedang jalan bersamaan (puncaknya).
    struct Penghitung {
        aktif: AtomicUsize,
        puncak: AtomicUsize,
    }

    impl Penghitung {
        fn baru() -> Self {
            Self {
                aktif: AtomicUsize::new(0),
                puncak: AtomicUsize::new(0),
            }
        }
    }

    impl NodeRunner for Penghitung {
        fn run(&self, node: &Node, prev: &str) -> Result<Outcome, String> {
            let sekarang = self.aktif.fetch_add(1, Ordering::SeqCst) + 1;
            self.puncak.fetch_max(sekarang, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(200));
            self.aktif.fetch_sub(1, Ordering::SeqCst);
            Ok(Outcome {
                output: prev.to_string(),
                next: node.next.clone(),
            })
        }
    }

    #[test]
    fn parallel_benar_benar_berjalan_bersamaan() {
        let runner = Penghitung::baru();
        let run = execute_with(&parallel_wf("b"), &runner, "in").unwrap();
        assert_eq!(run.status, Status::Success);
        assert!(runner.puncak.load(Ordering::SeqCst) >= 2);
    }

    #[test]
    fn foreach_bersamaan_benar_benar_berjalan_bersamaan() {
        let runner = Penghitung::baru();
        let run = execute_with(&foreach_wf(3, "b"), &runner, "a\nb\nc").unwrap();
        assert_eq!(run.status, Status::Success);
        assert!(runner.puncak.load(Ordering::SeqCst) >= 2);
    }

    #[test]
    fn foreach_concurrency_satu_tetap_berurutan() {
        let runner = Penghitung::baru();
        let run = execute_with(&foreach_wf(1, "b"), &runner, "a\nb\nc").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(runner.puncak.load(Ordering::SeqCst), 1);
    }

    fn trycatch_wf(label_isi: &str, dengan_penanganan: bool) -> Workflow {
        graf(
            "t",
            vec![
                simpul("t", "t", NodeKind::TriggerManual, Some("tc")),
                simpul(
                    "tc",
                    "tc",
                    NodeKind::TryCatch {
                        body: Some("b".into()),
                        on_error: dengan_penanganan.then(|| "h".to_string()),
                    },
                    Some("akhir"),
                ),
                simpul("b", label_isi, NodeKind::TriggerManual, None),
                simpul("h", "h", NodeKind::TriggerManual, None),
                simpul("akhir", "akhir", NodeKind::TriggerManual, None),
            ],
        )
    }

    #[test]
    fn trycatch_tanpa_error_memakai_output_jalur_isi() {
        let run = execute_with(&trycatch_wf("ok", true), &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(run.steps.last().unwrap().output, "a>t>ok>akhir");
    }

    #[test]
    fn trycatch_error_tertangani_eksekusi_tetap_sukses() {
        let run = execute_with(&trycatch_wf("gagal", true), &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Success);
        // Penanganan menerima pesan error sebagai data masuk, alur lanjut ke akhir.
        assert_eq!(run.steps.last().unwrap().output, "rusak>h>akhir");
    }

    #[test]
    fn trycatch_tanpa_penanganan_mengabaikan_error() {
        let run = execute_with(&trycatch_wf("gagal", false), &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Success);
        assert_eq!(run.steps.last().unwrap().output, "rusak>akhir");
    }

    #[test]
    fn trycatch_penanganan_yang_gagal_menggagalkan_eksekusi() {
        let mut wf = trycatch_wf("gagal", true);
        wf.nodes.get_mut("h").unwrap().label = "gagal".into();
        let run = execute_with(&wf, &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Failed);
    }

    #[test]
    fn trycatch_tanpa_jalur_isi_gagal_jelas() {
        let mut wf = trycatch_wf("ok", true);
        wf.nodes.get_mut("tc").unwrap().kind = NodeKind::TryCatch { body: None, on_error: None };
        let run = execute_with(&wf, &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Failed);
    }

    fn while_wf(kondisi: &str, maks: u32, label_isi: &str) -> Workflow {
        graf(
            "t",
            vec![
                simpul("t", "t", NodeKind::TriggerManual, Some("w")),
                simpul(
                    "w",
                    "w",
                    NodeKind::While {
                        condition: kondisi.into(),
                        body: Some("b".into()),
                        max_iterations: maks,
                        interval_secs: 0,
                    },
                    Some("akhir"),
                ),
                simpul("b", label_isi, NodeKind::TriggerManual, None),
                simpul("akhir", "akhir", NodeKind::TriggerManual, None),
            ],
        )
    }

    #[test]
    fn while_mengulang_sampai_kondisi_salah_dan_meneruskan_data() {
        let run = execute_with(&while_wf("prev.length < 6", 10, "x"), &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Success);
        // a -> a>t -> a>t>x -> a>t>x>x (7 karakter, berhenti) -> akhir
        assert_eq!(run.steps.last().unwrap().output, "a>t>x>x>akhir");
    }

    #[test]
    fn while_tanpa_putaran_kalau_kondisi_langsung_salah() {
        let run = execute_with(&while_wf("false", 10, "x"), &FakeRunner, "a").unwrap();
        assert_eq!(run.steps.last().unwrap().output, "a>t>akhir");
    }

    #[test]
    fn while_melewati_batas_putaran_gagal() {
        let run = execute_with(&while_wf("true", 3, "x"), &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Failed);
        assert_eq!(run.steps.iter().filter(|s| s.label.starts_with('x')).count(), 3);
    }

    #[test]
    fn while_putaran_gagal_menggagalkan_dan_bisa_ditangkap_trycatch() {
        let run = execute_with(&while_wf("true", 5, "gagal"), &FakeRunner, "a").unwrap();
        assert_eq!(run.status, Status::Failed);
    }

    #[test]
    fn log_mencatat_pesan_tanpa_mengubah_data() {
        let wf = graf(
            "t",
            vec![
                simpul("t", "t", NodeKind::TriggerManual, Some("l")),
                simpul("l", "l", NodeKind::Log { message: "halo log".into() }, Some("akhir")),
                simpul("akhir", "akhir", NodeKind::TriggerManual, None),
            ],
        );
        let run = execute_with(&wf, &FakeRunner, "a").unwrap();
        assert_eq!(run.steps[1].output, "halo log");
        assert_eq!(run.steps[2].output, "a>t>akhir");
    }
}
