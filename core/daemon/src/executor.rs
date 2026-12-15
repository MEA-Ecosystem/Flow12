//! Execution engine: menjalankan satu [`Workflow`] node demi node.
//!
//! Alur dimulai dari `entry_node`, mengikuti `next` (atau cabang yang dipilih
//! runner), dan berhenti saat tidak ada node berikutnya atau ada node gagal.
//! Output tiap node diteruskan ke node sesudahnya.

use crate::model::{Node, NodeId, NodeKind, QueryFormat as ModelQueryFormat, ValidationError, Workflow, ScriptLanguage};
use crate::query::QueryFormat;
use crate::variables::VariableStore;
use crate::{http, nodes, python, query, script};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Hasil satu node yang berhasil.
pub struct Outcome {
    /// Diteruskan sebagai input node berikutnya.
    pub output: String,
    /// Node berikutnya; `None` berarti alur selesai.
    pub next: Option<NodeId>,
}

/// Implementasi per jenis node. Dipisah dari engine supaya engine bisa
/// dites tanpa menyentuh filesystem, shell, atau jaringan.
pub trait NodeRunner {
    fn run(&self, node: &Node, prev_output: &str) -> Result<Outcome, String>;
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
}

impl DefaultRunner {
    pub fn new(vars: VariableStore) -> Self {
        Self { vars }
    }
}

impl NodeRunner for DefaultRunner {
    fn run(&self, node: &Node, prev_output: &str) -> Result<Outcome, String> {
        let vars = &self.vars;

        let mut next = node.next.clone();
        let output = match &node.kind {
            // Trigger meneruskan input dari pemicunya.
            NodeKind::TriggerManual
            | NodeKind::TriggerSchedule { .. }
            | NodeKind::TriggerFileWatch { .. } => prev_output.to_string(),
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
        };
        Ok(Outcome { output, next })
    }
}

/// Mengganti `{{prev.output}}` dengan output node sebelumnya, dan
/// `{{var.NAMA}}` dengan nilai variable global bernama `NAMA` (lihat
/// modul `variables`). Gagal (bukan diam-diam dikosongkan) kalau
/// `{{var.NAMA}}` dipakai tapi `NAMA` tidak terdaftar atau gagal diakses
/// (mis. keychain OS tidak bisa dibuka) — supaya typo nama variable
/// ketahuan saat workflow jalan, bukan lolos dengan isi kosong.
pub fn render(template: &str, prev_output: &str, vars: &VariableStore) -> Result<String, String> {
    let with_prev = template.replace("{{prev.output}}", prev_output);

    let mut result = String::with_capacity(with_prev.len());
    let mut rest = with_prev.as_str();
    while let Some(start) = rest.find("{{var.") {
        result.push_str(&rest[..start]);
        let after_marker = &rest[start + "{{var.".len()..];
        let Some(end) = after_marker.find("}}") else {
            // Tidak ada `}}` penutup: sisanya bukan placeholder, salin apa adanya.
            result.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let name = &after_marker[..end];
        let value = vars
            .resolve(name)
            .map_err(|e| format!("gagal membaca {{{{var.{name}}}}}: {e}"))?;
        result.push_str(&value);
        rest = &after_marker[end + "}}".len()..];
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
pub fn execute_observed(
    workflow: &Workflow,
    runner: &dyn NodeRunner,
    input: &str,
    observe: &mut dyn FnMut(RunEvent<'_>),
) -> Result<Execution, ValidationError> {
    workflow.validate()?;

    let mut execution = Execution {
        id: Uuid::new_v4(),
        workflow_id: workflow.id,
        status: Status::Success,
        started_at: Utc::now(),
        steps: Vec::new(),
    };
    observe(RunEvent::Started { run_id: execution.id });

    let mut current = Some(workflow.entry_node.clone());
    let mut prev_output = input.to_string();

    // Aman dari loop tanpa henti: `validate` sudah menolak alur berputar.
    while let Some(id) = current {
        let node = &workflow.nodes[&id];
        observe(RunEvent::StepStarted { node });
        let result = run_with_retry(runner, node, &prev_output, &mut |attempt, error| {
            observe(RunEvent::StepRetry { node, attempt, error });
        });
        let (status, output) = match result {
            Ok(outcome) => {
                current = outcome.next;
                prev_output = outcome.output.clone();
                (Status::Success, outcome.output)
            }
            Err(message) => {
                current = None;
                execution.status = Status::Failed;
                (Status::Failed, message)
            }
        };

        execution.steps.push(Step {
            node_id: id,
            label: node.label.clone(),
            status,
            output,
            finished_at: Utc::now(),
        });
        let step = execution.steps.last().expect("langkah baru saja ditambahkan");
        observe(RunEvent::StepFinished { node, step });
    }

    observe(RunEvent::Finished { execution: &execution });
    Ok(execution)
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
    fn render_tanpa_placeholder_apa_pun() {
        let tmp = tempfile::tempdir().unwrap();
        let vars = VariableStore::new(tmp.path());
        assert_eq!(render("teks biasa saja", "x", &vars).unwrap(), "teks biasa saja");
    }
}
