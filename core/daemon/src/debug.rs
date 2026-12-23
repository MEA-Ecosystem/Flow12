//! Debug: workflow dijalankan node demi node di atas mesin mode bayangan, jadi
//! tanpa efek nyata. Eksekusi berhenti di dalam runner sampai ada perintah.

use crate::executor::{self, NodeRunner, Outcome, RunEvent, Status};
use crate::model::{Node, NodeId, Workflow};
use crate::shadow::{calm, ShadowRunner, ShadowStep};
use std::collections::HashSet;
use std::path::Path;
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
    stopped: bool,
    breakpoints: HashSet<NodeId>,
}

struct Pausing {
    inner: ShadowRunner,
    control: Mutex<Control>,
    steps: Arc<Mutex<Vec<ShadowStep>>>,
}

fn done_steps(steps: &Mutex<Vec<ShadowStep>>) -> Vec<ShadowStep> {
    steps.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

impl NodeRunner for Pausing {
    fn redact(&self, text: &str) -> String {
        self.inner.redact(text)
    }

    fn render(&self, template: &str, prev: &str) -> Result<String, String> {
        self.inner.render(template, prev)
    }

    fn load_workflow(&self, id: Uuid) -> Result<Workflow, String> {
        self.inner.load_workflow(id)
    }

    fn run(&self, node: &Node, prev: &str) -> Result<Outcome, String> {
        let mut input = prev.to_string();
        {
            // Jalur paralel bergiliran di kunci ini.
            let mut control = self.control.lock().unwrap_or_else(|p| p.into_inner());
            if control.stopped {
                return Err(STOPPED.to_string());
            }
            if !control.resume || control.breakpoints.contains(&node.id) {
                let state = State {
                    paused: true,
                    node_id: Some(node.id.clone()),
                    label: Some(node.label.clone()),
                    input: self.inner.redact(prev),
                    status: Status::Success,
                    steps: done_steps(&self.steps),
                };
                let command = control.states.send(state).ok().and_then(|()| control.commands.recv().ok());
                let Some(command) = command else {
                    control.stopped = true;
                    return Err(STOPPED.to_string());
                };
                control.resume = command.resume;
                control.breakpoints = command.breakpoints;
                if let Some(edited) = command.input {
                    input = edited;
                }
            }
        }
        self.inner.run(node, &input)
    }
}

/// Satu sesi debug. Membuang sesi menghentikan eksekusinya.
pub struct Session {
    commands: Sender<Command>,
    states: Receiver<State>,
}

impl Session {
    /// Mulai. Tanpa breakpoint berhenti di node pertama; kalau ada, jalan sampai breakpoint.
    pub fn start(root: &Path, workflow: &Workflow, breakpoints: Vec<NodeId>) -> Result<(Self, State), String> {
        let workflow = calm(workflow.clone());
        workflow.validate().map_err(|e| e.to_string())?;
        let (command_tx, command_rx) = channel();
        let (state_tx, state_rx) = channel();
        let steps = Arc::new(Mutex::new(Vec::new()));
        let runner = Pausing {
            inner: ShadowRunner::new(root, workflow.id, false)?,
            control: Mutex::new(Control {
                commands: command_rx,
                states: state_tx.clone(),
                resume: !breakpoints.is_empty(),
                stopped: false,
                breakpoints: breakpoints.into_iter().collect(),
            }),
            steps: Arc::clone(&steps),
        };
        std::thread::spawn(move || {
            let result = executor::execute_observed(&workflow, &runner, "", &mut |event| {
                if let RunEvent::StepFinished { step, .. } = event {
                    let plan = runner.inner.plans.lock().unwrap_or_else(|p| p.into_inner()).get(&step.node_id).cloned();
                    steps.lock().unwrap_or_else(|p| p.into_inner()).push(ShadowStep {
                        node_id: step.node_id.clone(),
                        label: step.label.clone(),
                        status: step.status,
                        output: step.output.clone(),
                        plan: plan.map(|p| runner.inner.redact(&p)),
                    });
                }
            });
            let _ = state_tx.send(State {
                paused: false,
                node_id: None,
                label: None,
                input: String::new(),
                status: result.map_or(Status::Failed, |e| e.status),
                steps: done_steps(&steps),
            });
        });
        let session = Self { commands: command_tx, states: state_rx };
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
