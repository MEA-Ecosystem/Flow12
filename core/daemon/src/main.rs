//! Entry point binary `flow12d`.
//!
//! Perintah:
//!   flow12d              daftar workflow
//!   flow12d new <nama>   buat workflow kosong
//!   flow12d run <id>     jalankan satu workflow
//!   flow12d daemon       jalankan jadwal & pantau file sampai dihentikan
//!   flow12d alarm test|off  coba atau matikan alarm di daemon
//!   flow12d mcp          server MCP lewat stdio untuk asisten AI
//!   flow12d remote [list|allow <id>|deny <id>]  workflow yang boleh dipakai AI dari jarak jauh

use anyhow::{bail, Context};
use flow12d::executor::{execute, DefaultRunner, Execution, Status};
use flow12d::ipc::{send, Request};
use flow12d::{daemon, mcp, remote};
use flow12d::model::Workflow;
use flow12d::storage::{data_dir, WorkflowStore};
use flow12d::variables::VariableStore;
use std::path::Path;
use uuid::Uuid;

fn main() -> anyhow::Result<()> {
    let root = data_dir()?;

    // Log daemon ditulis ke <data_dir>/daemon.log (BUKAN cuma stderr),
    // karena saat daemon dijalankan di background oleh aplikasi desktop
    // (bukan dari terminal manual), stderr-nya tidak terlihat sama
    // sekali -- stderr tetap ditulis juga untuk mode interaktif
    // (`flow12d daemon` langsung dari terminal). Dibuka dengan append
    // supaya riwayat dari sesi sebelumnya tidak hilang; file ini TIDAK
    // dirotasi/dibatasi ukurannya saat ini -- jika suatu saat ini jadi
    // masalah, lihat crate tracing-appender untuk rotasi harian.
    let log_path = root.join("daemon.log");
    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path);

    let env_filter = || tracing_subscriber::EnvFilter::from_default_env();

    match log_file {
        Ok(file) => {
            tracing_subscriber::fmt()
                .with_env_filter(env_filter())
                .with_writer(std::sync::Mutex::new(file))
                .with_ansi(false) // file teks biasa, tanpa kode warna ANSI
                .init();
        }
        Err(e) => {
            // Tidak bisa menulis file log (mis. masalah permission) --
            // daemon tetap jalan, jatuh kembali ke stderr seperti
            // sebelumnya, supaya kegagalan logging tidak menggagalkan
            // daemon itu sendiri.
            tracing_subscriber::fmt()
                .with_env_filter(env_filter())
                .with_writer(std::io::stderr)
                .init();
            tracing::warn!("gagal membuka {}: {e} -- log ditulis ke stderr saja", log_path.display());
        }
    }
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
        ["remote"] | ["remote", "list"] => {
            let access = remote::load(&root)?;
            for id in access.ids() {
                let name = store.load(id).map_or_else(|_| "(tidak ditemukan)".into(), |wf| wf.name);
                println!("{id}  {name}");
            }
            if access.ids().next().is_none() {
                println!("belum ada workflow yang diizinkan untuk akses jarak jauh");
            }
        }
        ["remote", action @ ("allow" | "deny"), id] => {
            let id = Uuid::parse_str(id).context("ID workflow tidak valid")?;
            let mut access = remote::load(&root)?;
            if *action == "allow" {
                let wf = store.load(id)?;
                access.allow(id);
                println!("diizinkan: {}", wf.name);
                if !wf.enabled {
                    eprintln!("catatan: workflow ini nonaktif; aktifkan dulu di Flow12 supaya AI bisa menjalankannya");
                }
            } else {
                access.deny(id);
                println!("dicabut: {id}");
            }
            remote::save(&root, &access)?;
        }
        ["mcp"] => mcp::serve(&root, std::io::stdin().lock(), std::io::stdout().lock())?,
        _ => bail!("pemakaian: flow12d [new <nama> | run <id> | daemon | alarm test|off | mcp | remote [list|allow <id>|deny <id>]]"),
    }

    Ok(())
}

fn report(root: &Path, run: &Execution) {
    for step in &run.steps {
        println!("[{:?}] {}: {}", step.status, step.label, step.output);
    }
    daemon::record(root, run);
}
