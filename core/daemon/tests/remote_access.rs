//! Akses jarak jauh ke MCP: hanya workflow yang diizinkan yang terlihat dan bisa dijalankan.

use flow12d::mcp::{handle_as, Access};
use flow12d::model::Workflow;
use flow12d::remote::{self, RemoteAccess};
use flow12d::storage::WorkflowStore;
use serde_json::{json, Value};
use std::path::Path;

fn call(root: &Path, access: Access, name: &str, arguments: Value) -> Value {
    let message = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": arguments },
    });
    handle_as(root, &message.to_string(), access).unwrap()["result"].clone()
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

fn simpan(root: &Path, enabled: bool) -> Workflow {
    let mut wf = Workflow::new_empty("Tes Remote");
    wf.enabled = enabled;
    WorkflowStore::new(root).save(&mut wf).unwrap();
    wf
}

fn izinkan(root: &Path, wf: &Workflow) {
    let mut access = remote::load(root).unwrap();
    access.allow(wf.id);
    remote::save(root, &access).unwrap();
}

#[test]
fn tanpa_daftar_remote_tidak_melihat_apa_pun() {
    let tmp = tempfile::tempdir().unwrap();
    simpan(tmp.path(), true);
    let result = call(tmp.path(), Access::Remote, "list_workflows", json!({}));
    assert_eq!(text(&result).trim(), "[]");
}

#[test]
fn remote_hanya_melihat_yang_diizinkan_sedangkan_lokal_melihat_semua() {
    let tmp = tempfile::tempdir().unwrap();
    let boleh = simpan(tmp.path(), true);
    let rahasia = simpan(tmp.path(), true);
    izinkan(tmp.path(), &boleh);

    let remote_view = call(tmp.path(), Access::Remote, "list_workflows", json!({}));
    assert!(text(&remote_view).contains(&boleh.id.to_string()));
    assert!(!text(&remote_view).contains(&rahasia.id.to_string()));

    let local_view = call(tmp.path(), Access::Local, "list_workflows", json!({}));
    assert!(text(&local_view).contains(&rahasia.id.to_string()));
}

#[test]
fn remote_ditolak_menjalankan_yang_belum_diizinkan_dan_tidak_ada_yang_berjalan() {
    let tmp = tempfile::tempdir().unwrap();
    let wf = simpan(tmp.path(), true);

    let result = call(tmp.path(), Access::Remote, "run_workflow", json!({ "id": wf.id }));
    assert_eq!(result["isError"], true);

    let history = call(tmp.path(), Access::Local, "workflow_history", json!({ "id": wf.id }));
    assert_eq!(text(&history).trim(), "[]");
}

#[test]
fn remote_menjalankan_yang_diizinkan_dan_riwayatnya_terbuka() {
    let tmp = tempfile::tempdir().unwrap();
    let wf = simpan(tmp.path(), true);
    izinkan(tmp.path(), &wf);

    let result = call(tmp.path(), Access::Remote, "run_workflow", json!({ "id": wf.id }));
    assert_eq!(result["isError"], false);
    let history = call(tmp.path(), Access::Remote, "workflow_history", json!({ "id": wf.id }));
    assert_eq!(history["isError"], false);
    assert!(text(&history).contains(&wf.id.to_string()));
}

#[test]
fn riwayat_workflow_yang_tidak_diizinkan_juga_ditolak() {
    let tmp = tempfile::tempdir().unwrap();
    let wf = simpan(tmp.path(), true);
    let result = call(tmp.path(), Access::Remote, "workflow_history", json!({ "id": wf.id }));
    assert_eq!(result["isError"], true);
}

#[test]
fn diizinkan_tapi_nonaktif_tetap_ditolak() {
    let tmp = tempfile::tempdir().unwrap();
    let wf = simpan(tmp.path(), false);
    izinkan(tmp.path(), &wf);
    let result = call(tmp.path(), Access::Remote, "run_workflow", json!({ "id": wf.id }));
    assert_eq!(result["isError"], true);
}

#[test]
fn id_yang_ada_dan_yang_tidak_ada_dijawab_sama() {
    let tmp = tempfile::tempdir().unwrap();
    let ada = simpan(tmp.path(), true);
    let hantu = uuid::Uuid::new_v4();

    let a = call(tmp.path(), Access::Remote, "run_workflow", json!({ "id": ada.id }));
    let b = call(tmp.path(), Access::Remote, "run_workflow", json!({ "id": hantu }));
    assert_eq!(text(&a), text(&b));
}

#[test]
fn daftar_rusak_berarti_semua_ditolak() {
    let tmp = tempfile::tempdir().unwrap();
    let wf = simpan(tmp.path(), true);
    izinkan(tmp.path(), &wf);
    std::fs::write(tmp.path().join("remote-access.json"), "{ rusak").unwrap();

    let result = call(tmp.path(), Access::Remote, "run_workflow", json!({ "id": wf.id }));
    assert_eq!(result["isError"], true);
    let list = call(tmp.path(), Access::Remote, "list_workflows", json!({}));
    assert_eq!(text(&list).trim(), "[]");
}

#[test]
fn akses_lokal_tidak_terpengaruh_daftar_kosong() {
    let tmp = tempfile::tempdir().unwrap();
    let wf = simpan(tmp.path(), true);
    assert_eq!(remote::load(tmp.path()).unwrap(), RemoteAccess::default());
    let result = call(tmp.path(), Access::Local, "run_workflow", json!({ "id": wf.id }));
    assert_eq!(result["isError"], false);
}
