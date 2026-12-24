//! Debug: workflow dijalankan node demi node. Bawaannya di atas mesin mode
//! bayangan (tanpa efek nyata); mode asli benar-benar menjalankan node dan
//! tercatat di riwayat. Eksekusi berhenti di dalam runner sampai ada perintah.

use crate::executor::{self, DefaultRunner, NodeRunner, Outcome, RunEvent, Status};
use crate::model::{Node, NodeId, Workflow};
use crate::shadow::{calm, ShadowRunner, ShadowStep};
use crate::variables::VariableStore;
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const STOPPED: &str = "debug dihentikan";

/// Keadaan yang dilaporkan ke aplikasi.
#[derive(Debug, Clone, serde::Serialize)]
pub struct State {
    /// `true` = menunggu di `node_id`; `false` = selesai.
    pub paused: bool,
    pub node_id: Option<NodeId>,
    pub label: Option<String>,
    pub input: String,
    pub status: Status,
    pub steps: Vec<ShadowStep>,
}

struct Command {
    /// Lanjut sampai breakpoint berikutnya (bukan hanya satu node).
    resume: bool,
    input: Option<String>,
    breakpoints: HashSet<NodeId>,
}

struct Control {
    commands: Receiver<Command>,
    states: Sender<State>,
    resume: bool,
    breakpoints: HashSet<NodeId>,
}

enum Inner {
    Shadow(Box<ShadowRunner>),
    Real(DefaultRunner),
}

impl Inner {
    fn runner(&self) -> &dyn NodeRunner {
        match self {
            Inner::Shadow(r) => r.as_ref(),
            Inner::Real(r) => r,
        }
    }

    fn plan(&self, id: &str) -> Option<String> {
        match self {
            Inner::Shadow(r) => {
                let plan = r.plans.lock().unwrap_or_else(|p| p.into_inner()).get(id).cloned();
                plan.map(|p| r.redact(&p))
            }
            Inner::Real(_) => None,
        }
    }
}

struct Pausing {
    inner: Inner,
    /// Di luar kunci supaya Stop bisa dikirim selagi sebuah node berjalan.
    stopped: Arc<AtomicBool>,
    control: Mutex<Control>,
    steps: Arc<Mutex<Vec<ShadowStep>>>,
}

fn done_steps(steps: &Mutex<Vec<ShadowStep>>) -> Vec<ShadowStep> {
    steps.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

impl NodeRunner for Pausing {
    fn redact(&self, text: &str) -> String {
        self.inner.runner().redact(text)
    }

    fn render(&self, template: &str, prev: &str) -> Result<String, String> {
        self.inner.runner().render(template, prev)
    }

    fn load_workflow(&self, id: Uuid) -> Result<Workflow, String> {
        self.inner.runner().load_workflow(id)
    }

    fn run(&self, node: &Node, prev: &str) -> Result<Outcome, String> {
        let mut input = prev.to_string();
        {
            // Jalur paralel bergiliran di kunci ini.
            let mut control = self.control.lock().unwrap_or_else(|p| p.into_inner());
            if self.stopped.load(Ordering::SeqCst) {
                return Err(STOPPED.to_string());
            }
            if !control.resume || control.breakpoints.contains(&node.id) {
                let state = State {
                    paused: true,
                    node_id: Some(node.id.clone()),
                    label: Some(node.label.clone()),
                    input: self.redact(prev),
                    status: Status::Success,
                    steps: done_steps(&self.steps),
                };
                let command = control.states.send(state).ok().and_then(|()| control.commands.recv().ok());
                let Some(command) = command else {
                    self.stopped.store(true, Ordering::SeqCst);
                    return Err(STOPPED.to_string());
                };
                control.resume = command.resume;
                control.breakpoints = command.breakpoints;
                if let Some(edited) = command.input {
                    input = edited;
                }
            }
        }
        if self.stopped.load(Ordering::SeqCst) {
            return Err(STOPPED.to_string());
        }
        self.inner.runner().run(node, &input)
    }
}

/// Satu sesi debug. Membuang sesi menghentikan eksekusinya.
pub struct Session {
    commands: Sender<Command>,
    states: Receiver<State>,
    stopped: Arc<AtomicBool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

impl Session {
    /// Penanda henti, untuk dipegang di luar sesi (node yang sedang berjalan
    /// diselesaikan, node berikutnya tidak dijalankan).
    pub fn stopper(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stopped)
    }

    /// Mulai. Tanpa breakpoint berhenti di node pertama; kalau ada, jalan sampai breakpoint.
    /// `real` = efek benar-benar terjadi. `simulate_reads` hanya berlaku untuk
    /// mode aman (workflow yang belum diperiksa user).
    pub fn start(
        root: &Path,
        workflow: &Workflow,
        breakpoints: Vec<NodeId>,
        real: bool,
        simulate_reads: bool,
    ) -> Result<(Self, State), String> {
        if real && workflow.pending_review {
            return Err("workflow ini belum kamu periksa; pakai debug aman".to_string());
        }
        if real && crate::shadow::gui_active(root) {
            return Err("sedang mode bayangan; debug asli terkunci".to_string());
        }
        let workflow = if real { workflow.clone() } else { calm(workflow.clone()) };
        workflow.validate().map_err(|e| e.to_string())?;
        let inner = if real {
            Inner::Real(DefaultRunner::new(VariableStore::new(root)))
        } else {
            Inner::Shadow(Box::new(ShadowRunner::new(root, workflow.id, simulate_reads)?))
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let root = root.to_path_buf();
        let (command_tx, command_rx) = channel();
        let (state_tx, state_rx) = channel();
        let steps = Arc::new(Mutex::new(Vec::new()));
        let runner = Pausing {
            inner,
            stopped: Arc::clone(&stopped),
            control: Mutex::new(Control {
                commands: command_rx,
                states: state_tx.clone(),
                resume: !breakpoints.is_empty(),
                breakpoints: breakpoints.into_iter().collect(),
            }),
            steps: Arc::clone(&steps),
        };
        std::thread::spawn(move || {
            let result = executor::execute_observed(&workflow, &runner, "", &mut |event| {
                if let RunEvent::StepFinished { step, .. } = event {
                    let plan = runner.inner.plan(&step.node_id);
                    steps.lock().unwrap_or_else(|p| p.into_inner()).push(ShadowStep {
                        node_id: step.node_id.clone(),
                        label: step.label.clone(),
                        status: step.status,
                        output: step.output.clone(),
                        plan,
                    });
                }
            });
            if let (true, Ok(run)) = (real, &result) {
                crate::daemon::record(&root, run);
            }
            let _ = state_tx.send(State {
                paused: false,
                node_id: None,
                label: None,
                input: String::new(),
                status: result.map_or(Status::Failed, |e| e.status),
                steps: done_steps(&steps),
            });
        });
        let session = Self { commands: command_tx, states: state_rx, stopped };
        let first = session.wait()?;
        Ok((session, first))
    }

    fn wait(&self) -> Result<State, String> {
        self.states.recv().map_err(|_| "sesi debug terputus".to_string())
    }

    pub fn advance(&self, resume: bool, input: Option<String>, breakpoints: Vec<NodeId>) -> Result<State, String> {
        self.commands
            .send(Command { resume, input, breakpoints: breakpoints.into_iter().collect() })
            .map_err(|_| "sesi debug sudah selesai".to_string())?;
        self.wait()
    }
}
