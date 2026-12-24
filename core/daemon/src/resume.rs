//! Ulang dari node yang gagal: node yang sudah berhasil tidak dijalankan lagi.

use crate::executor::{Execution, Status};
use crate::model::{NodeId, Workflow};
use crate::run_log;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Plan {
    pub node_id: NodeId,
    pub label: String,
    pub input: String,
}

/// Isi cabang sebuah node (ForEach, Parallel, dst.), tanpa jalur lanjutannya.
fn body(workflow: &Workflow, id: &str) -> HashSet<NodeId> {
    let mut seen = HashSet::new();
    let mut stack: Vec<NodeId> = workflow.nodes[id].branch_starts().into_iter().map(Into::into).collect();
    while let Some(next) = stack.pop() {
        if let Some(node) = workflow.nodes.get(&next) {
            if seen.insert(next) {
                stack.extend(node.referenced_next_ids());
            }
        }
    }
    seen
}

/// Menentukan titik lanjut dari eksekusi terakhir `workflow`.
pub fn plan(root: &Path, workflow: &Workflow) -> Result<Plan, String> {
    // Terbaru lebih dulu. Run lama dipakai kalau run terakhir hasil ulangan.
    let runs: Vec<Execution> = run_log::recent(root, workflow.id, 20).map_err(|e| e.to_string())?;
    let last = runs.first().ok_or("workflow ini belum pernah dijalankan")?;
    if last.status != Status::Failed {
        return Err("eksekusi terakhir berhasil; tidak ada yang perlu diulang".to_string());
    }
    let failed = last
        .steps
        .iter()
        .rev()
        .find(|s| s.status == Status::Failed && workflow.nodes.contains_key(&s.node_id))
        .ok_or("node yang gagal sudah tidak ada di workflow; jalankan dari awal")?;

    // Node di dalam perulangan/cabang diulang dari pemilik terluarnya.
    let owners: Vec<(&NodeId, HashSet<NodeId>)> = workflow
        .nodes
        .keys()
        .map(|id| (id, body(workflow, id)))
        .filter(|(_, inside)| inside.contains(&failed.node_id))
        .collect();
    let target = owners
        .iter()
        .find(|(id, _)| owners.iter().all(|(_, inside)| !inside.contains(*id)))
        .map_or(&failed.node_id, |(id, _)| *id);

    let node = &workflow.nodes[target];
    let input = if *target == workflow.entry_node {
        String::new()
    } else {
        runs.iter()
            .find_map(|run| {
                run.steps.iter().rev().find(|s| {
                    s.status == Status::Success
                        && workflow
                            .nodes
                            .get(&s.node_id)
                            .is_some_and(|p| p.referenced_next_ids().iter().any(|n| n == target))
                })
            })
            .map(|s| s.output.clone())
            .ok_or("hasil node sebelumnya tidak ada di riwayat; jalankan dari awal")?
    };
    if input.contains("•••") {
        return Err("data sebelum node ini berisi secret yang disensor; jalankan dari awal".to_string());
    }
    Ok(Plan { node_id: target.clone(), label: node.label.clone(), input })
}
