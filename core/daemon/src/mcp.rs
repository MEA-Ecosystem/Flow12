//! Server MCP lewat stdio: asisten AI di komputer yang sama bisa melihat dan
//! menjalankan workflow. Tidak membuka port jaringan apa pun.
//!
//! Protokolnya JSON-RPC 2.0, satu pesan per baris.

use crate::executor::{execute, DefaultRunner, Execution};
use crate::ipc::{send, Request, Response};
use crate::storage::WorkflowStore;
use crate::variables::VariableStore;
use crate::{daemon, run_log};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::Path;
use uuid::Uuid;

const PROTOCOL_VERSION: &str = "2025-06-18";

/// Batas output per node yang dikirim ke AI, dalam karakter.
const OUTPUT_LIMIT: usize = 4_000;

/// Melayani sampai stdin ditutup oleh aplikasi AI.
pub fn serve(root: &Path, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle(root, &line) {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// Balasan untuk satu pesan. Notifikasi (tanpa `id`) tidak dibalas.
pub fn handle(root: &Path, line: &str) -> Option<Value> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Some(error(Value::Null, -32700, "pesan bukan JSON"));
    };
    let id = message.get("id")?.clone();
    let method = message["method"].as_str()?;
    let params = &message["params"];

    let result = match method {
        "initialize" => json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "flow12", "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let outcome = call(root, params["name"].as_str().unwrap_or(""), &params["arguments"]);
            let (text, is_error) = match outcome {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
        }
        _ => return Some(error(id, -32601, "metode tidak dikenal")),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tools() -> Value {
    let by_id = json!({
        "type": "object",
        "properties": { "id": { "type": "string", "description": "ID dari list_workflows" } },
        "required": ["id"],
    });
    json!([
        {
            "name": "list_workflows",
            "description": "Daftar workflow Flow12 di komputer ini beserta ID, status aktif, dan node-nya.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "run_workflow",
            "description": "Jalankan satu workflow aktif sekarang dan kembalikan hasil tiap node. Workflow bisa menjalankan program dan mengubah file, jadi jalankan hanya kalau user memintanya.",
            "inputSchema": by_id,
        },
        {
            "name": "workflow_history",
            "description": "Lima eksekusi terakhir sebuah workflow.",
            "inputSchema": by_id,
        },
    ])
}

fn call(root: &Path, name: &str, arguments: &Value) -> Result<String, String> {
    let store = WorkflowStore::new(root);
    let id = || {
        arguments["id"]
            .as_str()
            .and_then(|text| Uuid::parse_str(text).ok())
            .ok_or_else(|| "argumen 'id' harus ID workflow yang valid".to_string())
    };
    let pretty = |value: Value| serde_json::to_string_pretty(&value).map_err(|e| e.to_string());

    match name {
        "list_workflows" => {
            let all = store.load_all().map_err(|e| e.to_string())?;
            pretty(
                all.iter()
                    .map(|wf| {
                        let mut nodes: Vec<String> = wf
                            .nodes
                            .values()
                            .map(|n| format!("{} ({})", n.label, n.kind.type_name()))
                            .collect();
                        nodes.sort();
                        json!({ "id": wf.id, "name": wf.name, "enabled": wf.enabled, "nodes": nodes })
                    })
                    .collect(),
            )
        }
        "run_workflow" => {
            let id = id()?;
            let workflow = store.load(id).map_err(|e| e.to_string())?;
            // Hasil impor selalu nonaktif; AI tidak boleh melewati pemeriksaan itu.
            if !workflow.enabled {
                return Err(
                    "workflow ini nonaktif. Minta user memeriksa lalu mengaktifkannya di Flow12."
                        .to_string(),
                );
            }
            // Lewat daemon bila aktif. Dicek dulu supaya eksekusi yang gagal
            // di tengah jalan tidak diulang secara lokal.
            let run = if send(root, &Request::Ping).is_ok() {
                match send(root, &Request::Run { id }).map_err(|e| e.to_string())? {
                    Response::Run { execution } => execution,
                    Response::Error { message } => return Err(message),
                    _ => return Err("balasan daemon tidak dikenal".to_string()),
                }
            } else {
                let runner = DefaultRunner::new(VariableStore::new(root));
                let run = execute(&workflow, &runner).map_err(|e| e.to_string())?;
                daemon::record(root, &run);
                run
            };
            pretty(shorten(&run)?)
        }
        "workflow_history" => {
            let runs = run_log::recent(root, id()?, 5).map_err(|e| e.to_string())?;
            pretty(runs.iter().map(shorten).collect::<Result<_, _>>()?)
        }
        _ => Err(format!("alat '{name}' tidak ada")),
    }
}

/// Memotong output yang panjang supaya tidak membanjiri percakapan.
fn shorten(run: &Execution) -> Result<Value, String> {
    let mut value = serde_json::to_value(run).map_err(|e| e.to_string())?;
    for step in value["steps"].as_array_mut().into_iter().flatten() {
        let Some(output) = step["output"].as_str() else {
            continue;
        };
        if let Some((cut, _)) = output.char_indices().nth(OUTPUT_LIMIT) {
            step["output"] = json!(format!("{}… (dipotong)", &output[..cut]));
        }
    }
    Ok(value)
}
