//! Mode Bayangan: menjalankan workflow tanpa efek nyata.
//!
//! Memakai engine yang sama dengan eksekusi asli (cabang, loop, ForEach,
//! SubWorkflow), tetapi dengan runner yang hanya menghitung dan membaca.
//! Tidak menulis apa pun: tanpa riwayat, variabel, notifikasi, atau jaringan,
//! dan secret tidak pernah diambil untuk mengisi template.

use crate::executor::{self, render_with, DefaultRunner, NodeRunner, Outcome, Status};
use crate::model::{Node, NodeId, NodeKind, QueryFormat as ModelFormat, ScriptLanguage, Workflow};
use crate::query::QueryFormat;
use crate::variables::VariableStore;
use crate::{nodes, query, run_log};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use uuid::Uuid;

// ------------------------------------------------------------- status mode
// Dua sumber: user di aplikasi (penanda file, lintas proses) dan AI sendiri
// lewat shadow_open (di memori proses server MCP).

const GUI_FILE: &str = "shadow-gui";
/// Penanda yang tidak diperbarui selama ini dianggap sisa aplikasi yang mati.
const GUI_STALE: Duration = Duration::from_secs(15);

/// Mode yang dibuka AI berakhir sendiri kalau tidak dipakai selama ini.
const AI_IDLE: Duration = Duration::from_secs(30 * 60);

static AI_OPEN: Mutex<Vec<(PathBuf, Instant)>> = Mutex::new(Vec::new());

/// Dipanggil aplikasi: nyalakan (dan ulangi berkala) atau matikan penanda.
pub fn set_gui(root: &Path, on: bool) -> std::io::Result<()> {
    let file = root.join(GUI_FILE);
    if on {
        std::fs::write(file, b"1")
    } else {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

pub fn gui_active(root: &Path) -> bool {
    std::fs::metadata(root.join(GUI_FILE))
        .and_then(|m| m.modified())
        .is_ok_and(|at| at.elapsed().map_or(true, |age| age < GUI_STALE))
}

/// `on` juga memulai ulang hitungan 30 menit.
pub fn set_ai(root: &Path, on: bool) {
    let mut open = AI_OPEN.lock().unwrap_or_else(|p| p.into_inner());
    open.retain(|(p, _)| p != root);
    if on {
        open.push((root.to_path_buf(), Instant::now()));
    }
}

pub fn ai_active(root: &Path) -> bool {
    let open = AI_OPEN.lock().unwrap_or_else(|p| p.into_inner());
    open.iter().any(|(p, used)| p == root && used.elapsed() < AI_IDLE)
}

/// Hasil satu node dalam mode bayangan.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ShadowStep {
    pub node_id: NodeId,
    pub label: String,
    pub status: Status,
    pub output: String,
    /// Terisi kalau node disimulasikan: apa yang *akan* dilakukan.
    pub plan: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Report {
    pub status: Status,
    pub steps: Vec<ShadowStep>,
}

pub(crate) struct ShadowRunner {
    vars: VariableStore,
    real: DefaultRunner,
    /// Nilai SetVariable selama uji ini saja.
    overlay: Mutex<HashMap<String, String>>,
    pub(crate) plans: Mutex<HashMap<NodeId, String>>,
    /// Output node dari eksekusi asli terakhir, pengganti hasil node simulasi.
    last: HashMap<NodeId, String>,
    simulate_reads: bool,
}

/// Tanpa jeda dan pengulangan.
pub(crate) fn calm(mut workflow: Workflow) -> Workflow {
    for node in workflow.nodes.values_mut() {
        node.run.retries = 0;
        if let NodeKind::While { interval_secs, .. } = &mut node.kind {
            *interval_secs = 0;
        }
    }
    workflow
}

impl ShadowRunner {
    pub(crate) fn new(root: &Path, workflow_id: Uuid, simulate_reads: bool) -> Result<Self, String> {
        let last = run_log::recent(root, workflow_id, 1)
            .map_err(|e| e.to_string())?
            .into_iter()
            .flat_map(|run| run.steps)
            .filter(|s| s.status == Status::Success)
            .map(|s| (s.node_id, s.output))
            .collect();
        Ok(Self {
            vars: VariableStore::new(root),
            real: DefaultRunner::new(VariableStore::new(root)),
            overlay: Mutex::default(),
            plans: Mutex::default(),
            last,
            simulate_reads,
        })
    }

    fn fill(&self, template: &str, prev: &str) -> Result<String, String> {
        render_with(template, prev, &|name| {
            if let Some(value) = self.overlay.lock().unwrap_or_else(|p| p.into_inner()).get(name) {
                return Ok(value.clone());
            }
            let all = self.vars.list().map_err(|e| e.to_string())?;
            let var = all
                .into_iter()
                .find(|v| v.name == name)
                .ok_or_else(|| format!("variable '{name}' tidak ditemukan"))?;
            Ok(if var.is_secret { "•••".to_string() } else { var.value.unwrap_or_default() })
        })
    }

    /// Mencatat rencana, lalu meneruskan hasil terakhir (atau input apa adanya).
    fn simulate(&self, node: &Node, prev: &str, plan: String) -> String {
        self.plans.lock().unwrap_or_else(|p| p.into_inner()).insert(node.id.clone(), plan);
        self.last.get(&node.id).cloned().unwrap_or_else(|| prev.to_string())
    }
}

impl NodeRunner for ShadowRunner {
    fn redact(&self, text: &str) -> String {
        self.real.redact(text)
    }

    fn render(&self, template: &str, prev_output: &str) -> Result<String, String> {
        self.fill(template, prev_output)
    }

    fn load_workflow(&self, id: Uuid) -> Result<Workflow, String> {
        self.real.load_workflow(id).map(calm)
    }

    fn run(&self, node: &Node, prev: &str) -> Result<Outcome, String> {
        let f = |t: &str| self.fill(t, prev);
        let output = match &node.kind {
            // Murni hitungan: aman dijalankan asli.
            NodeKind::TriggerManual
            | NodeKind::TriggerSchedule { .. }
            | NodeKind::TriggerFileWatch { .. }
            | NodeKind::TriggerWebhook { .. }
            | NodeKind::TriggerSystemEvent { .. }
            | NodeKind::Condition { .. }
            | NodeKind::Switch { .. }
            | NodeKind::Transform { language: ScriptLanguage::Javascript, .. } => {
                return self.real.run(node, prev);
            }
            NodeKind::Log { message } => f(message)?,
            NodeKind::Template { template } => f(template)?,
            NodeKind::Regex { mode, pattern, replacement, group, input } => {
                nodes::regex_with(*mode, pattern, replacement, *group, input.as_deref(), prev, &f)?
            }
            NodeKind::Query { path, format } => {
                let format = match format {
                    ModelFormat::Json => QueryFormat::Json,
                    ModelFormat::Csv => QueryFormat::Csv,
                };
                query::query_path(format, &f(path)?, prev)?
            }
            NodeKind::ReadFile { path } => {
                let path = nodes::expand(f(path)?);
                if self.simulate_reads {
                    self.simulate(node, prev, format!("membaca file {}", path.display()))
                } else {
                    std::fs::read_to_string(&path)
                        .map_err(|e| format!("gagal membaca {}: {e}", path.display()))?
                }
            }
            NodeKind::ListFiles { path, pattern } => {
                let path = nodes::expand(f(path)?);
                if self.simulate_reads {
                    self.simulate(node, prev, format!("membaca isi folder {}", path.display()))
                } else {
                    nodes::list_dir(path, pattern.as_deref())?
                }
            }
            NodeKind::SetVariable { name, value } => {
                let value = f(value)?;
                self.overlay.lock().unwrap_or_else(|p| p.into_inner()).insert(name.clone(), value.clone());
                self.simulate(node, prev, format!("menyimpan variable {name} = {value}"));
                prev.to_string()
            }
            NodeKind::Delay { seconds } => {
                self.simulate(node, prev, format!("menunggu {seconds} detik"));
                prev.to_string()
            }
            // Semua yang berefek. Ditulis satu per satu supaya jenis node baru
            // tidak diam-diam dijalankan asli.
            NodeKind::Transform { expression, language: ScriptLanguage::Python } => {
                self.simulate(node, prev, format!("menjalankan Python: {expression}"))
            }
            NodeKind::HttpRequest { url, method, body, .. } => {
                let mut plan = format!("mengirim HTTP {method:?} ke {}", f(url)?);
                if let Some(body) = body {
                    plan.push_str(&format!("\nbody: {}", f(body)?));
                }
                self.simulate(node, prev, plan)
            }
            NodeKind::RunShellCommand { command, args, .. } => {
                let mut line = vec![f(command)?];
                for arg in args {
                    line.push(f(arg)?);
                }
                self.simulate(node, prev, format!("menjalankan: {}", line.join(" ")))
            }
            NodeKind::Telegram { chat_id, text, .. } => {
                let plan = format!("mengirim Telegram ke {}: {}", f(chat_id)?, f(text)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::Email { to, subject, attachments, .. } => {
                let mut plan = format!("mengirim email ke {}: {}", f(to)?, f(subject)?);
                let files = f(attachments)?;
                if !files.trim().is_empty() {
                    plan.push_str(&format!("\nlampiran: {files}"));
                }
                self.simulate(node, prev, plan)
            }
            NodeKind::DownloadFile { url, path, .. } => {
                let path = f(path)?;
                let plan = format!("mengunduh {} ke {path}", f(url)?);
                self.simulate(node, &path, plan)
            }
            NodeKind::Discord { content, .. } => {
                let plan = format!("mengirim Discord: {}", f(content)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::BrowserOpen { url, .. } => {
                let plan = format!("membuka {} di browser", f(url)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::BrowserClick { target, .. } => {
                let plan = format!("mengklik {} di browser", f(target)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::BrowserType { target, text, .. } => {
                let plan = format!("mengisi {} di browser dengan: {}", f(target)?, f(text)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::BrowserRead { .. } => self.simulate(node, prev, "membaca halaman browser".to_string()),
            NodeKind::BrowserSelect { target, option, .. } => {
                let plan = format!("memilih {} pada {} di browser", f(option)?, f(target)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::BrowserWait { target, .. } => {
                let plan = format!("menunggu {} muncul di browser", f(target)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::BrowserScreenshot { path, .. } => {
                let plan = format!("menyimpan screenshot ke {}", f(path)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::Approval { message, .. } => {
                let plan = format!("meminta persetujuan user: {}", f(message)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::Notify { title, message } => {
                let plan = format!("menampilkan notifikasi {}: {}", f(title)?, f(message)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::WriteFile { path, content } => {
                let plan = format!("menimpa {} dengan: {}", f(path)?, f(content)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::AppendFile { path, content } => {
                let plan = format!("menambah ke {}: {}", f(path)?, f(content)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::MoveFile { from, to } => {
                let plan = format!("memindahkan {} ke {}", f(from)?, f(to)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::CopyFile { from, to } => {
                let plan = format!("menyalin {} ke {}", f(from)?, f(to)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::DeleteFile { path, recursive } => {
                let folder = if *recursive { " beserta isinya" } else { "" };
                let plan = format!("MENGHAPUS {}{folder}", f(path)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::Archive { mode, source, dest } => {
                let plan = format!("arsip {mode:?}: {} ke {}", f(source)?, f(dest)?);
                self.simulate(node, prev, plan)
            }
            NodeKind::Clipboard { mode, .. } => {
                self.simulate(node, prev, format!("mengakses clipboard ({mode:?})"))
            }
            NodeKind::ForEach { .. }
            | NodeKind::Parallel { .. }
            | NodeKind::TryCatch { .. }
            | NodeKind::While { .. }
            | NodeKind::SubWorkflow { .. } => {
                return Err("node ini hanya bisa diuji lewat mode bayangan seluruh workflow".to_string());
            }
        };
        Ok(Outcome { output, next: node.next.clone() })
    }
}

/// Urutan node dari entry (melebar); node yang tidak tersambung di belakang.
fn graph_order(workflow: &Workflow) -> Vec<NodeId> {
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    let mut queue = VecDeque::from([workflow.entry_node.clone()]);
    while let Some(id) = queue.pop_front() {
        let Some(node) = workflow.nodes.get(&id) else { continue };
        if seen.insert(id.clone()) {
            order.push(id);
            queue.extend(node.referenced_next_ids());
        }
    }
    let mut rest: Vec<NodeId> = workflow.nodes.keys().filter(|id| !seen.contains(*id)).cloned().collect();
    rest.sort();
    order.extend(rest);
    order
}

/// Menguji `workflow` dalam mode bayangan. `selected` berisi label/ID node;
/// kosong berarti seluruh workflow. `simulate_reads` untuk workflow yang belum
/// diperiksa user, supaya isi file tidak bisa diambil lewat uji coba.
pub fn run(
    root: &Path,
    workflow: &Workflow,
    selected: &[String],
    input: &str,
    simulate_reads: bool,
) -> Result<Report, String> {
    let workflow = calm(workflow.clone());
    workflow.validate().map_err(|e| e.to_string())?;
    let runner = ShadowRunner::new(root, workflow.id, simulate_reads)?;

    if selected.is_empty() {
        let execution = executor::execute_with(&workflow, &runner, input).map_err(|e| e.to_string())?;
        let plans = runner.plans.lock().unwrap_or_else(|p| p.into_inner());
        let steps = execution
            .steps
            .into_iter()
            .map(|s| ShadowStep {
                plan: plans.get(&s.node_id).cloned(),
                node_id: s.node_id,
                label: s.label,
                status: s.status,
                output: s.output,
            })
            .collect();
        return Ok(Report { status: execution.status, steps });
    }

    let mut chosen = HashSet::new();
    for wanted in selected {
        let node = workflow
            .nodes
            .values()
            .find(|n| &n.id == wanted || n.label.eq_ignore_ascii_case(wanted))
            .ok_or_else(|| format!("node '{wanted}' tidak ditemukan"))?;
        chosen.insert(node.id.clone());
    }

    let order = graph_order(&workflow);
    let mut produced: HashMap<NodeId, String> = HashMap::new();
    let mut status = Status::Success;
    let mut steps = Vec::new();
    for id in order.iter().filter(|id| chosen.contains(*id)) {
        let node = &workflow.nodes[id];
        let parents: Vec<&NodeId> = order
            .iter()
            .filter(|p| workflow.nodes[*p].referenced_next_ids().contains(id))
            .collect();
        // Induk terpilih, lalu input pemanggil, lalu eksekusi asli terakhir.
        let prev = parents
            .iter()
            .find_map(|p| produced.get(*p))
            .cloned()
            .or_else(|| (!input.is_empty()).then(|| input.to_string()))
            .or_else(|| parents.iter().find_map(|p| runner.last.get(*p)).cloned())
            .unwrap_or_default();
        let (step_status, output) = match runner.run(node, &prev) {
            Ok(outcome) => {
                produced.insert(id.clone(), outcome.output.clone());
                (Status::Success, outcome.output)
            }
            Err(message) => {
                status = Status::Failed;
                (Status::Failed, message)
            }
        };
        steps.push(ShadowStep {
            node_id: id.clone(),
            label: node.label.clone(),
            status: step_status,
            output: runner.redact(&output),
            plan: runner.plans.lock().unwrap_or_else(|p| p.into_inner()).get(id).map(|p| runner.redact(p)),
        });
    }
    Ok(Report { status, steps })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_ai_berakhir_setelah_lama_tidak_dipakai() {
        let root = Path::new("/uji-kedaluwarsa");
        set_ai(root, true);
        assert!(ai_active(root));
        let Some(old) = Instant::now().checked_sub(AI_IDLE) else { return };
        AI_OPEN.lock().unwrap().iter_mut().filter(|(p, _)| p == root).for_each(|e| e.1 = old);
        assert!(!ai_active(root));
        set_ai(root, false);
    }
}
