//! Server MCP: protokol dasar dan pagar keamanannya.

use flow12d::mcp::{handle, serve};
use flow12d::model::Workflow;
use flow12d::storage::WorkflowStore;
use serde_json::{json, Value};
use std::path::Path;

fn ask(root: &Path, method: &str, params: Value) -> Value {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    handle(root, &message.to_string()).unwrap()
}

fn call(root: &Path, name: &str, arguments: Value) -> Value {
    let params = json!({ "name": name, "arguments": arguments });
    ask(root, "tools/call", params)["result"].clone()
}

fn simpan(root: &Path, enabled: bool) -> Workflow {
    let mut wf = Workflow::new_empty("Tes MCP");
    wf.enabled = enabled;
    WorkflowStore::new(root).save(&mut wf).unwrap();
    wf
}

#[test]
fn notifikasi_tidak_dibalas_dan_satu_balasan_per_baris() {
    let tmp = tempfile::tempdir().unwrap();
    let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n\
                 {\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n\
                 {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";
    let mut output = Vec::new();
    serve(tmp.path(), input.as_bytes(), &mut output).unwrap();
    let text = String::from_utf8(output).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.contains("run_workflow"));
}

#[test]
fn metode_asing_dijawab_error() {
    let tmp = tempfile::tempdir().unwrap();
    let reply = ask(tmp.path(), "server/discover", json!({}));
    assert_eq!(reply["error"]["code"], -32601);
}

#[test]
fn workflow_aktif_bisa_dijalankan_dan_tercatat() {
    let tmp = tempfile::tempdir().unwrap();
    let wf = simpan(tmp.path(), true);
    let result = call(tmp.path(), "run_workflow", json!({ "id": wf.id }));
    assert_eq!(result["isError"], false);
    let history = call(tmp.path(), "workflow_history", json!({ "id": wf.id }));
    let text = history["content"][0]["text"].as_str().unwrap();
    assert!(text.contains(&wf.id.to_string()));
}

#[test]
fn workflow_nonaktif_ditolak() {
    let tmp = tempfile::tempdir().unwrap();
    let wf = simpan(tmp.path(), false);
    let result = call(tmp.path(), "run_workflow", json!({ "id": wf.id }));
    assert_eq!(result["isError"], true);
}
