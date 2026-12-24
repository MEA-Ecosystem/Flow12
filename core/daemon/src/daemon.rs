//! Loop daemon: jadwal, pantau file, dan permintaan IPC dari UI.

use crate::alert;
use crate::auth;
use crate::executor::{DefaultRunner, Execution, Status};
use crate::ipc::{self, Request, Response};
use crate::live_log::{self, execute_live};
use crate::mcp_http::Supervisor;
use crate::run_log;
use crate::scheduler::{Marks, Missed, Scheduler};
use crate::storage::WorkflowStore;
use crate::term;
use crate::tunnel::Runner as TunnelRunner;
use crate::variables::VariableStore;
use anyhow::Context;
use chrono::Local;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use uuid::Uuid;

const TICK: Duration = Duration::from_secs(2);

/// Berjalan sampai menerima [`Request::Stop`].
pub fn serve(root: &Path) -> anyhow::Result<()> {
    let store = WorkflowStore::new(root);
    let stop = Arc::new(AtomicBool::new(false));

    let (dir, flag): (PathBuf, _) = (root.to_path_buf(), stop.clone());
    ipc::serve(root, move |request| answer(&dir, &flag, request))
        .context("gagal membuka IPC, mungkin daemon lain sudah berjalan")?;

    let mut scheduler = Scheduler::with_marks(load_marks(root));
    let mut running = Vec::new();
    let mut remote_http = Supervisor::new(root);
    let mut tunnel = TunnelRunner::new(root);

    while !stop.load(Ordering::SeqCst) {
        let (done, still): (Vec<_>, Vec<_>) = running
            .into_iter()
            .partition(|(_, _, handle): &(Uuid, String, thread::JoinHandle<_>)| {
                handle.is_finished()
            });
        running = still;
        for (id, name, handle) in done {
            match handle.join() {
                Ok(Ok(run)) => {
                    record(root, &run);
                    if run.status == Status::Failed {
                        let error = run.steps.last().map_or_else(String::new, |s| {
                            format!("{}: {}", s.label, s.output)
                        });
                        alert::fire(root, &name, &error);
                    }
                }
                Ok(Err(e)) => alert::fire(root, &name, &format!("workflow tidak valid: {e}")),
                Err(_) => alert::fire(root, &name, "workflow berhenti tidak wajar"),
            }
            scheduler.finished(id);
        }

        // Dimuat ulang tiap putaran supaya perubahan workflow langsung berlaku.
        let vars = VariableStore::new(root);
        let jobs = scheduler.tick(&store.load_all()?, Local::now(), &vars);
        // Disimpan sebelum dijalankan, supaya tidak terulang kalau daemon mati.
        if let Some(marks) = scheduler.take_changed_marks() {
            save_marks(root, marks);
        }
        notify_missed(&scheduler.take_missed());
        for job in jobs {
            let id = job.workflow.id;
            let name = job.workflow.name.clone();
            let runner = DefaultRunner::new(VariableStore::new(root));
            let handle = thread::spawn(move || execute_live(&job.workflow, &runner, &job.input));
            running.push((id, name, handle));
        }
        // Menyalakan/mematikan server MCP jarak jauh sesuai remote-access.json.
        remote_http.tick();
        // Menjalankan/mematikan tunnel cloudflared sesuai permintaan di remote-access.json.
        tunnel.tick();
        thread::sleep(TICK);
    }
    Ok(())
}

fn marks_path(root: &Path) -> PathBuf {
    root.join("schedule-state.json")
}

/// File hilang atau rusak berarti mulai dari nol, tanpa susulan.
fn load_marks(root: &Path) -> Marks {
    std::fs::read(marks_path(root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_marks(root: &Path, marks: &Marks) {
    let result = serde_json::to_vec(marks)
        .map_err(std::io::Error::from)
        .and_then(|bytes| crate::storage::write_atomic(&marks_path(root), &bytes));
    if let Err(e) = result {
        eprintln!("gagal menyimpan catatan jadwal: {e}");
    }
}

fn notify_missed(missed: &[Missed]) {
    if missed.is_empty() {
        return;
    }
    let total: usize = missed.iter().map(|m| m.missed).sum();
    let detail = missed
        .iter()
        .map(|m| format!("{}: {} terlewat, dijalankan {}x", m.name, m.missed, m.runs))
        .collect::<Vec<_>>()
        .join("\n");
    if let Err(e) = crate::notify::send(&format!("Flow12: {total} jadwal terlewat"), &detail) {
        // Server tanpa desktop: cukup dicatat sebagai informasi.
        println!("notifikasi desktop tidak tersedia ({e}); susulan:\n{detail}");
    }
}

/// Ulang dari node yang gagal, lalu mencatat hasilnya.
pub fn resume(root: &Path, id: Uuid) -> Result<Execution, String> {
    let workflow = WorkflowStore::new(root).load(id).map_err(|e| e.to_string())?;
    let plan = crate::resume::plan(root, &workflow)?;
    let runner = DefaultRunner::new(VariableStore::new(root));
    let execution = crate::live_log::execute_live_from(&workflow, &runner, &plan.node_id, &plan.input)
        .map_err(|e| e.to_string())?;
    record(root, &execution);
    Ok(execution)
}

/// Mencatat hasil eksekusi ke log.
pub fn record(root: &Path, run: &Execution) {
    if let Err(e) = run_log::append(root, run) {
        eprintln!("gagal menulis log eksekusi: {e}");
    }
}

fn unit(result: Result<(), String>) -> Response {
    match result {
        Ok(()) => Response::Ok,
        Err(message) => Response::Error { message },
    }
}

fn answer(root: &Path, stop: &AtomicBool, request: Request) -> Response {
    match request {
        Request::Ping => Response::Ok,
        Request::Alarm => Response::Alarm {
            ringing: alert::ringing(),
        },
        Request::Silence => {
            alert::silence();
            Response::Ok
        }
        Request::TestAlert => {
            alert::fire(root, "Tes peringatan", "Ini hanya percobaan.");
            Response::Ok
        }
        Request::Stop => {
            stop.store(true, Ordering::SeqCst);
            Response::Ok
        }
        Request::StopWorkflow { id } => Response::Stopped {
            count: crate::executor::stop_workflow_runs(id),
        },
        Request::Events { since } => {
            let batch = live_log::poll(since);
            Response::Events {
                epoch: batch.epoch,
                next: batch.next,
                events: batch.events,
            }
        }
        Request::TermCreate {
            cwd,
            shell,
            cols,
            rows,
            origin,
        } => match term::create(term::CreateOptions {
            cwd,
            shell,
            cols,
            rows,
            origin,
        }) {
            Ok(session) => Response::TermCreated { session },
            Err(message) => Response::Error { message },
        },
        Request::TermWrite { id, data } => unit(term::write(&id, &data)),
        Request::TermResize { id, cols, rows } => unit(term::resize(&id, cols, rows)),
        Request::TermKill { id } => unit(term::kill(&id)),
        Request::TermList => Response::TermList {
            sessions: term::list(),
        },
        Request::TermRead { id, since, wait_ms } => match term::read(&id, since, wait_ms) {
            Ok(c) => Response::TermOutput {
                next: c.next,
                data: c.data,
                truncated: c.truncated,
                exited: c.exited,
            },
            Err(message) => Response::Error { message },
        },
        Request::AuthCallback { code } => match auth::exchange_code(root, &code) {
            Ok(_session) => {
                tracing::info!("login berhasil, token tersimpan");
                // Best-effort: kegagalan di sini TIDAK menggagalkan
                // login -- token sudah tersimpan valid, UI cukup pakai
                // fallback inisial sampai percobaan refresh berikutnya
                // (lewat AuthStatus/polling) berhasil.
                match auth::refresh_profile(root) {
                    Ok(p) => tracing::info!(
                        "profil berhasil diambil: display_name={:?} avatar_url={:?}",
                        p.display_name,
                        p.avatar_url
                    ),
                    Err(e) => tracing::warn!("gagal mengambil profil setelah login: {e}"),
                }
                Response::Ok
            }
            Err(e) => {
                tracing::warn!("exchange_code gagal: {e}");
                Response::Error {
                    message: e.to_string(),
                }
            }
        },
        Request::AuthStatus => match auth::load(root) {
            Ok(Some(session)) => Response::AuthStatus {
                logged_in: true,
                profile: session.profile,
            },
            Ok(None) => Response::AuthStatus {
                logged_in: false,
                profile: None,
            },
            Err(e) => Response::Error {
                message: e.to_string(),
            },
        },
        Request::AuthLogout => match auth::logout(root) {
            Ok(()) => Response::Ok,
            Err(e) => Response::Error {
                message: e.to_string(),
            },
        },
        Request::Resume { id } => match resume(root, id) {
            Ok(execution) => Response::Run { execution },
            Err(message) => Response::Error { message },
        },
        request @ (Request::Run { id } | Request::RunAlert { id }) => {
            let runner = DefaultRunner::new(VariableStore::new(root));
            let result = WorkflowStore::new(root)
                .load(id)
                .map_err(|e| e.to_string())
                .and_then(|wf| execute_live(&wf, &runner, "").map_err(|e| e.to_string()));
            match result {
                Ok(execution) => {
                    record(root, &execution);
                    if matches!(request, Request::RunAlert { .. })
                        && execution.status == Status::Failed
                    {
                        let name = WorkflowStore::new(root)
                            .load(id)
                            .map_or_else(|_| "Workflow".into(), |w| w.name);
                        let error = execution.steps.last().map_or_else(String::new, |s| {
                            format!("{}: {}", s.label, s.output)
                        });
                        alert::fire(root, &name, &error);
                    }
                    Response::Run { execution }
                }
                Err(message) => Response::Error { message },
            }
        }
    }
}
