//! Entry point binary `flow12d`.
//!
//! Perintah:
//!   flow12d              daftar workflow
//!   flow12d new <nama>   buat workflow kosong
//!   flow12d run <id>     jalankan satu workflow
//!   flow12d daemon       jalankan jadwal & pantau file sampai dihentikan
//!   flow12d alarm test|off  coba atau matikan alarm di daemon
//!   flow12d mcp          server MCP lewat stdio untuk asisten AI

use anyhow::{bail, Context};
use flow12d::executor::{execute, DefaultRunner, Execution, Status};
use flow12d::ipc::{send, Request};
use flow12d::{daemon, mcp};
use flow12d::model::Workflow;
use flow12d::storage::{data_dir, WorkflowStore};
use flow12d::variables::VariableStore;
use std::path::Path;
use uuid::Uuid;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let root = data_dir()?;
    let store = WorkflowStore::new(&root);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    match args.as_slice() {
        [] => {
            for wf in store.load_all()? {
                println!("{}  {}", wf.id, wf.name);
            }
        }
        ["new", name] => {
            let mut wf = Workflow::new_empty(*name);
            store.save(&mut wf)?;
            println!("{}", wf.id);
        }
        ["run", id] => {
            let id = Uuid::parse_str(id).context("ID workflow tidak valid")?;
            let runner = DefaultRunner::new(VariableStore::new(&root));
            let run = execute(&store.load(id)?, &runner)?;
            report(&root, &run);
            if run.status == Status::Failed {
                bail!("eksekusi gagal");
            }
        }
        ["daemon"] => {
            println!("flow12d berjalan, tekan Ctrl+C untuk berhenti");
            daemon::serve(&root)?;
        }
        ["alarm", action @ ("test" | "off")] => {
            let request = if *action == "test" {
                Request::TestAlert
            } else {
                Request::Silence
            };
            send(&root, &request).context("daemon tidak aktif")?;
        }
        ["mcp"] => mcp::serve(&root, std::io::stdin().lock(), std::io::stdout().lock())?,
        _ => bail!("pemakaian: flow12d [new <nama> | run <id> | daemon | alarm test|off | mcp]"),
    }

    Ok(())
}

fn report(root: &Path, run: &Execution) {
    for step in &run.steps {
        println!("[{:?}] {}: {}", step.status, step.label, step.output);
    }
    daemon::record(root, run);
}
