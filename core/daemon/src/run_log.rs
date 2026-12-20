//! Log eksekusi: satu baris JSON per eksekusi di `logs/flow12d.log`
//! (lihat `docs/file-conventions.md`).

use crate::executor::Execution;
use uuid::Uuid;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub fn log_path(data_dir: &Path) -> PathBuf {
    data_dir.join("logs").join("flow12d.log")
}

pub fn append(data_dir: &Path, execution: &Execution) -> std::io::Result<()> {
    let path = log_path(data_dir);
    std::fs::create_dir_all(data_dir.join("logs"))?;
    // Daemon bisa mencatat dari beberapa thread sekaligus.
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let mut line = serde_json::to_string(execution)?;
    line.push('\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// Eksekusi terakhir sebuah workflow, terbaru lebih dulu.
pub fn recent(data_dir: &Path, workflow_id: Uuid, limit: usize) -> std::io::Result<Vec<Execution>> {
    let text = match std::fs::read_to_string(log_path(data_dir)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(text
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Execution>(line).ok())
        .filter(|run| run.workflow_id == workflow_id)
        .take(limit)
        .collect())
}

/// Eksekusi terakhir lintas workflow yang lolos `keep`, terbaru lebih dulu.
pub fn recent_matching(
    data_dir: &Path,
    limit: usize,
    keep: impl Fn(&Execution) -> bool,
) -> std::io::Result<Vec<Execution>> {
    let text = match std::fs::read_to_string(log_path(data_dir)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(text
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Execution>(line).ok())
        .filter(|run| keep(run))
        .take(limit)
        .collect())
}

/// Satu eksekusi berdasarkan ID-nya (pencarian dari yang terbaru).
pub fn find(data_dir: &Path, run_id: Uuid) -> std::io::Result<Option<Execution>> {
    let text = match std::fs::read_to_string(log_path(data_dir)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let needle = run_id.to_string();
    Ok(text
        .lines()
        .rev()
        .filter(|line| line.contains(&needle))
        .filter_map(|line| serde_json::from_str::<Execution>(line).ok())
        .find(|run| run.id == run_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::{execute, DefaultRunner};
    use crate::model::Workflow;
    use crate::variables::VariableStore;

    #[test]
    fn tiap_eksekusi_menambah_satu_baris() {
        let tmp = tempfile::tempdir().unwrap();
        let vars_tmp = tempfile::tempdir().unwrap();
        let runner = DefaultRunner::new(VariableStore::new(vars_tmp.path()));
        let run = execute(&Workflow::new_empty("Tes"), &runner).unwrap();
        append(tmp.path(), &run).unwrap();
        append(tmp.path(), &run).unwrap();

        let isi = std::fs::read_to_string(log_path(tmp.path())).unwrap();
        assert_eq!(isi.lines().count(), 2);
        let balik: Execution = serde_json::from_str(isi.lines().next().unwrap()).unwrap();
        assert_eq!(balik.id, run.id);
        assert_eq!(recent(tmp.path(), run.workflow_id, 1).unwrap().len(), 1);
        assert_eq!(find(tmp.path(), run.id).unwrap().unwrap().id, run.id);
        assert!(find(tmp.path(), Uuid::new_v4()).unwrap().is_none());
    }
}
