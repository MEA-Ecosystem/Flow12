//! Alat MCP: hasil yang jujur dan ringkas, panduan, dan tulisan AI yang selalu menunggu persetujuan user.

use flow12d::mcp::{handle_as, Access};
use flow12d::model::Workflow;
use flow12d::remote;
use flow12d::storage::WorkflowStore;
use flow12d::variables::VariableStore;
use serde_json::{json, Value};
use std::path::Path;
use uuid::Uuid;

fn ask_as(root: &Path, access: Access, method: &str, params: Value) -> Value {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    handle_as(root, &message.to_string(), access).unwrap()
}

/// (isError, isi teks) dari satu pemanggilan alat.
fn tool_as(root: &Path, access: Access, name: &str, arguments: Value) -> (bool, String) {
    let reply = ask_as(root, access, "tools/call", json!({ "name": name, "arguments": arguments }));
    let result = &reply["result"];
    (result["isError"].as_bool().unwrap(), result["content"][0]["text"].as_str().unwrap().to_string())
}

fn tool(root: &Path, name: &str, arguments: Value) -> (bool, String) {
    tool_as(root, Access::Local, name, arguments)
}

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("bukan JSON ({e}): {text}"))
}

/// Workflow usulan AI yang valid: trigger lalu satu perintah.
fn spec(name: &str, command: &str, args: Value) -> Value {
    json!({
        "name": name,
        "nodes": [
            { "key": "t", "label": "Mulai", "type": "TriggerManual", "next": "c" },
            { "key": "c", "label": "Perintah", "type": "RunShellCommand", "command": command, "args": args }
        ]
    })
}

/// Meniru user yang memeriksa lalu mengaktifkan di aplikasi.
fn user_approves(root: &Path, id: &str) {
    let store = WorkflowStore::new(root);
    let mut workflow = store.load(id.parse().unwrap()).unwrap();
    workflow.enabled = true;
    store.save_for_user(&mut workflow).unwrap();
}

#[test]
fn server_memberi_petunjuk_dan_daftar_alat_lengkap() {
    let tmp = tempfile::tempdir().unwrap();
    let init = ask_as(tmp.path(), Access::Local, "initialize", json!({}));
    let instructions = init["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("hanya kalau user memintanya"));
    assert!(instructions.contains("failed"));

    let list = ask_as(tmp.path(), Access::Local, "tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for expected in [
        "list_workflows", "get_workflow", "run_workflow", "workflow_history", "get_run", "get_guide",
        "set_workflow_enabled", "create_workflow", "update_workflow", "delete_workflow", "list_variables", "get_node_help",
        "validate_workflow", "run_node", "recent_runs", "next_runs", "stop_run", "duplicate_workflow",
    ] {
        assert!(names.contains(&expected), "{expected} hilang: {names:?}");
    }
    let remote = ask_as(tmp.path(), Access::Remote, "tools/list", json!({}));
    let remote_names: Vec<&str> = remote["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    // Persetujuan user lewat pending_review (dan dialog konektor), jadi AI jarak jauh juga boleh menulis usulan.
    assert!(remote_names.contains(&"create_workflow") && remote_names.contains(&"update_workflow"));
    assert!(remote_names.contains(&"get_node_help"));
    assert!(remote_names.contains(&"get_workflow") && remote_names.contains(&"get_run"));
    let enabled_tool = list["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "set_workflow_enabled").unwrap();
    assert!(enabled_tool["description"].as_str().unwrap().contains("hanya kalau user memintanya"));
}

#[test]
fn panduan_per_topik_dan_topik_asing_dijelaskan() {
    let tmp = tempfile::tempdir().unwrap();
    let (error, overview) = tool(tmp.path(), "get_guide", json!({}));
    assert!(!error && overview.contains("get_guide"));
    let (_, create) = tool(tmp.path(), "get_guide", json!({ "topic": "buat" }));
    assert!(create.contains("\"key\"") && create.to_lowercase().contains("tepat satu trigger"));
    let (_, node) = tool(tmp.path(), "get_guide", json!({ "topic": "runshellcommand" }));
    assert!(node.contains("command") && node.contains("stderr"));
    let (error, unknown) = tool(tmp.path(), "get_guide", json!({ "topic": "tidak-ada" }));
    assert!(error && unknown.contains("Pilih:"));
}

#[test]
fn ringkasan_memuat_daftar_node_dan_isian_diminta_sekaligus() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, overview) = tool(tmp.path(), "get_guide", json!({}));
    assert!(overview.contains("get_node_help") && overview.contains("RunShellCommand") && overview.contains("ForEach"));
    assert!(overview.len() < 2_000, "ringkasan harus hemat token: {} karakter", overview.len());

    let (error, text) = tool(tmp.path(), "get_node_help", json!({ "types": ["httprequest", "Condition", "HttpRequest", "Gaib"] }));
    assert!(!error, "{text}");
    assert!(text.contains("url, method") && text.contains("on_true") && text.contains("tidak dikenal: Gaib"));
    assert_eq!(text.matches("HttpRequest:").count(), 1, "jenis yang sama tidak diulang");

    let (error, text) = tool(tmp.path(), "get_node_help", json!({ "types": ["Gaib"] }));
    assert!(error && text.contains("Pilih dari:"));
    let (error, _) = tool(tmp.path(), "get_node_help", json!({ "types": [] }));
    assert!(error);
    let many: Vec<String> = (0..9).map(|i| format!("n{i}")).collect();
    let (error, _) = tool(tmp.path(), "get_node_help", json!({ "types": many }));
    assert!(error, "lebih dari 8 jenis ditolak");
}

#[test]
fn usulan_ai_selalu_menunggu_user_dan_tidak_bisa_dilewati() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    let (error, created) = tool(root, "create_workflow", spec("Usulan", "echo", json!(["halo"])));
    assert!(!error, "{created}");
    let created = json_of(&created);
    assert_eq!((created["enabled"].as_bool(), created["pending_review"].as_bool()), (Some(false), Some(true)));
    let id = created["id"].as_str().unwrap().to_string();

    // Tidak bisa dijalankan dan tidak bisa diaktifkan oleh AI.
    let (error, text) = tool(root, "run_workflow", json!({ "id": id }));
    assert!(error && text.contains("belum disetujui user"), "{text}");
    let (error, text) = tool(root, "set_workflow_enabled", json!({ "id": id, "enabled": true }));
    assert!(error && text.contains("belum disetujui user"), "{text}");
    let (error, _) = tool(root, "set_workflow_enabled", json!({ "id": id, "enabled": true, "user_approved": false }));
    assert!(error);
    let listed = json_of(&tool(root, "list_workflows", json!({})).1);
    assert_eq!(listed[0]["pending_review"], true);

    // Menyimpan di aplikasi tanpa mengaktifkan tidak menghapus tanda; mengaktifkan menghapusnya.
    let store = WorkflowStore::new(root);
    let mut workflow = store.load(id.parse().unwrap()).unwrap();
    workflow.pending_review = false; // kiriman UI diabaikan
    store.save_for_user(&mut workflow).unwrap();
    assert!(store.load(id.parse().unwrap()).unwrap().pending_review);
    user_approves(root, &id);
    let approved = store.load(id.parse().unwrap()).unwrap();
    assert!(approved.enabled && !approved.pending_review);
    let (error, text) = tool(root, "run_workflow", json!({ "id": id }));
    assert!(!error, "{text}");

    // Mengubah workflow yang aktif menonaktifkannya lagi dan butuh persetujuan baru.
    let mut update = spec("Usulan v2", "echo", json!(["baru"]));
    update["id"] = json!(id);
    let (error, text) = tool(root, "update_workflow", update);
    assert!(!error, "{text}");
    assert!(json_of(&text)["next_step"].as_str().unwrap().contains("tadinya aktif"));
    let after = store.load(id.parse().unwrap()).unwrap();
    assert!((after.name.as_str(), after.enabled, after.pending_review) == ("Usulan v2", false, true));
    assert!(tool(root, "run_workflow", json!({ "id": id })).0);

    // AI boleh mematikan workflow yang sudah disetujui.
    user_approves(root, &id);
    let (error, text) = tool(root, "set_workflow_enabled", json!({ "id": id, "enabled": false }));
    assert!(!error && json_of(&text)["enabled"] == false);
    assert!(!store.load(id.parse().unwrap()).unwrap().enabled);
}

#[test]
fn spec_yang_salah_ditolak_dengan_pesan_jelas_dan_tidak_menyimpan_apa_apa() {
    let tmp = tempfile::tempdir().unwrap();
    let mut bad = spec("Rusak", "echo", json!([]));
    bad["nodes"][0]["next"] = json!("tidak-ada");
    let (error, text) = tool(tmp.path(), "create_workflow", bad);
    assert!(error && text.contains("tidak ada"), "{text}");
    assert!(WorkflowStore::new(tmp.path()).load_all().unwrap().is_empty());

    let (error, text) = tool(tmp.path(), "update_workflow", json!({ "id": "bukan-uuid", "name": "x", "nodes": [] }));
    assert!(error && text.contains("ID workflow"), "{text}");
}

#[test]
fn get_workflow_bisa_dikirim_balik_dan_secret_di_definisi_tersensor() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut body = spec("Kirim", "curl", json!(["-H", "Authorization: Bearer {{var.API}}"]));
    // Token yang diketik langsung (bukan secret terdaftar) tetap tersensor oleh pola yang dikenal.
    body["nodes"][1]["working_dir"] = json!("/tmp/bot123456789:AAEhBP0abcdefghijklmnopqrstuvwxyz123");
    let id = json_of(&tool(root, "create_workflow", body).1)["id"].as_str().unwrap().to_string();

    let (error, text) = tool(root, "get_workflow", json!({ "id": id }));
    assert!(!error);
    assert!(text.contains("{{var.API}}"), "template tetap terlihat");
    assert!(!text.contains("AAEhBP0abc") && text.contains("•••"), "{text}");
    let got = json_of(&text);
    assert_eq!((got["entry"].as_str(), got["nodes"][0]["type"].as_str()), (Some("n1"), Some("TriggerManual")));
    assert_eq!(got["nodes"][0]["next"], "n2");

    // Bentuk yang sama diterima update_workflow tanpa peringatan.
    let mut resend = got.clone();
    resend["name"] = json!("Kirim lagi");
    let (error, text) = tool(root, "update_workflow", resend);
    assert!(!error, "{text}");
    assert_eq!(json_of(&text)["warnings"], json!([]));
}

#[test]
fn tulisan_ai_jarak_jauh_tetap_usulan_dan_eksekusi_lain_tidak_bisa_diintip() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (error, text) = tool_as(root, Access::Remote, "create_workflow", spec("Dari jauh", "echo", json!([])));
    assert!(!error, "{text}");
    let created = json_of(&text);
    assert_eq!(created["enabled"], false);
    assert_eq!(created["pending_review"], true);
    // Buatan AI otomatis masuk daftar izin akses jarak jauh.
    let new_id = Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();
    assert!(remote::load(root).unwrap().allows(new_id));
    let (error, listed) = tool_as(root, Access::Remote, "list_workflows", json!({}));
    assert!(!error && listed.contains(&new_id.to_string()), "{listed}");
    let saved = WorkflowStore::new(root).load_all().unwrap();
    assert!(saved.len() == 1 && !saved[0].enabled && saved[0].pending_review);

    // Workflow milik user yang tidak diizinkan: dijawab sama seperti ID yang tidak ada.
    let mut mine = Workflow::new_empty("Milik user");
    WorkflowStore::new(root).save(&mut mine).unwrap();
    let mut attempt = spec("Timpa", "echo", json!([]));
    attempt["id"] = json!(mine.id);
    let (denied_error, denied) = tool_as(root, Access::Remote, "update_workflow", attempt);
    let mut ghost = spec("Timpa", "echo", json!([]));
    ghost["id"] = json!(uuid_nol());
    let (_, missing) = tool_as(root, Access::Remote, "update_workflow", ghost);
    assert!(denied_error && denied == missing, "{denied} vs {missing}");
    assert_eq!(WorkflowStore::new(root).load(mine.id).unwrap().name, "Milik user");

    // Setelah diizinkan, boleh diubah dari jauh (tetap jadi usulan nonaktif).
    remote::update(root, |a| {
        a.allow(mine.id);
        Ok(())
    })
    .unwrap();
    let mut allowed = spec("Diubah", "echo", json!([]));
    allowed["id"] = json!(mine.id);
    let (error, text) = tool_as(root, Access::Remote, "update_workflow", allowed);
    assert!(!error, "{text}");
    assert!(WorkflowStore::new(root).load(mine.id).unwrap().pending_review);

    let mut workflow = Workflow::new_empty("Rahasia");
    WorkflowStore::new(root).save(&mut workflow).unwrap();
    let (error, text) = tool(root, "run_workflow", json!({ "id": workflow.id }));
    assert!(!error, "{text}");
    let run_id = json_of(&text)["run_id"].as_str().unwrap().to_string();

    // Remote tanpa izin: dijawab sama seperti eksekusi yang tidak ada.
    let (error, denied) = tool_as(root, Access::Remote, "get_run", json!({ "run_id": run_id }));
    let (_, missing) = tool_as(root, Access::Remote, "get_run", json!({ "run_id": uuid_nol() }));
    assert!(error && denied == missing, "{denied} vs {missing}");
    // Setelah diizinkan, terbaca.
    remote::update(root, |a| {
        a.allow(workflow.id);
        Ok(())
    })
    .unwrap();
    let (error, text) = tool_as(root, Access::Remote, "get_run", json!({ "run_id": run_id }));
    assert!(!error && json_of(&text)["run_id"] == run_id.as_str());
    let (error, _) = tool_as(root, Access::Remote, "set_workflow_enabled", json!({ "id": workflow.id, "enabled": false }));
    assert!(!error, "mematikan workflow yang diizinkan boleh");
}

#[test]
fn validate_workflow_memeriksa_tanpa_menyimpan() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (error, text) = tool(root, "validate_workflow", spec("Cek", "echo", json!(["{{var.BELUM_ADA}}"])));
    assert!(!error, "{text}");
    let result = json_of(&text);
    assert_eq!(result["valid"], true);
    assert_eq!(result["missing_variables"], json!(["BELUM_ADA"]));

    let mut bad = spec("Rusak", "echo", json!([]));
    bad["nodes"][0]["next"] = json!("tidak-ada");
    let result = json_of(&tool(root, "validate_workflow", bad).1);
    assert_eq!(result["valid"], false);

    assert!(WorkflowStore::new(root).load_all().unwrap().is_empty(), "tidak menyimpan apa pun");
}

#[test]
fn salin_workflow_jadi_usulan_baru() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let id = json_of(&tool(root, "create_workflow", spec("Asli", "echo", json!(["a"]))).1)["id"].as_str().unwrap().to_string();
    user_approves(root, &id);
    let (error, text) = tool(root, "duplicate_workflow", json!({ "id": id }));
    assert!(!error, "{text}");
    let copy = json_of(&text);
    assert_eq!((copy["name"].as_str(), copy["enabled"].as_bool(), copy["pending_review"].as_bool()), (Some("Asli (salinan)"), Some(false), Some(true)));
    assert_ne!(copy["id"].as_str().unwrap(), id);
    assert_eq!(WorkflowStore::new(root).load_all().unwrap().len(), 2);
    assert!(remote::load(root).unwrap().allows(Uuid::parse_str(copy["id"].as_str().unwrap()).unwrap()));
}

#[test]
fn run_node_hanya_untuk_workflow_aktif_dan_satu_node() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let id = json_of(&tool(root, "create_workflow", spec("Uji", "echo", json!(["halo"]))).1)["id"].as_str().unwrap().to_string();
    let (error, text) = tool(root, "run_node", json!({ "id": id, "node": "Perintah" }));
    assert!(error && text.contains("belum disetujui user"), "{text}");

    user_approves(root, &id);
    let (error, text) = tool(root, "run_node", json!({ "id": id, "node": "perintah" }));
    assert!(!error, "{text}");
    assert_eq!(json_of(&text)["status"], "success");
    assert!(text.contains("halo"), "{text}");
    let (error, _) = tool(root, "run_node", json!({ "id": id, "node": "Tidak ada" }));
    assert!(error);
}

#[test]
fn recent_runs_lintas_workflow_dan_hanya_yang_gagal() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let ok = json_of(&tool(root, "create_workflow", spec("Sukses", "echo", json!(["ok"]))).1)["id"].as_str().unwrap().to_string();
    let bad = json_of(&tool(root, "create_workflow", spec("Gagal", "program-yang-tidak-ada-12345", json!([]))).1)["id"].as_str().unwrap().to_string();
    user_approves(root, &ok);
    user_approves(root, &bad);
    tool(root, "run_workflow", json!({ "id": ok }));
    tool(root, "run_workflow", json!({ "id": bad }));

    let all = json_of(&tool(root, "recent_runs", json!({})).1);
    assert_eq!(all.as_array().unwrap().len(), 2);
    let failed = json_of(&tool(root, "recent_runs", json!({ "only_failed": true })).1);
    assert_eq!(failed.as_array().unwrap().len(), 1);
    assert_eq!(failed[0]["workflow"], "Gagal");

    // Jarak jauh: hanya workflow yang diizinkan (buatan AI otomatis diizinkan; milik user tidak).
    let mut mine = Workflow::new_empty("Milik user");
    WorkflowStore::new(root).save(&mut mine).unwrap();
    let (error, text) = tool(root, "run_workflow", json!({ "id": mine.id }));
    assert!(!error, "{text}");
    let remote_view = json_of(&tool_as(root, Access::Remote, "recent_runs", json!({})).1);
    assert_eq!(remote_view.as_array().unwrap().len(), 2, "eksekusi workflow milik user tidak terlihat");
}

#[test]
fn next_runs_menjawab_jadwal_dan_stop_run_tanpa_daemon() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let scheduled = json!({
        "name": "Terjadwal",
        "nodes": [
            { "key": "t", "label": "Jadwal", "type": "TriggerSchedule", "cron_expr": "0 9 * * *", "next": "c" },
            { "key": "c", "label": "Perintah", "type": "RunShellCommand", "command": "echo", "args": [] }
        ]
    });
    let id = json_of(&tool(root, "create_workflow", scheduled).1)["id"].as_str().unwrap().to_string();
    let result = json_of(&tool(root, "next_runs", json!({ "id": id, "count": 2 })).1);
    assert_eq!(result["scheduled"], true);
    assert_eq!(result["next"].as_array().unwrap().len(), 2);
    assert_eq!(result["enabled"], false);
    assert!(result["note"].as_str().unwrap().contains("nonaktif"));

    let manual = json_of(&tool(root, "create_workflow", spec("Manual", "echo", json!([]))).1)["id"].as_str().unwrap().to_string();
    assert_eq!(json_of(&tool(root, "next_runs", json!({ "id": manual })).1)["scheduled"], false);

    // Tanpa daemon tidak ada yang bisa dihentikan, dan itu dijawab jujur (bukan error).
    let (error, text) = tool(root, "stop_run", json!({ "id": id }));
    assert!(!error && json_of(&text)["stopped"] == 0, "{text}");
}

#[test]
fn list_variables_hanya_nama_tanpa_nilai() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    VariableStore::new(root).set("tokengh", false, "nilai-rahasia-1234").unwrap();

    for access in [Access::Local, Access::Remote] {
        let (error, text) = tool_as(root, access, "list_variables", json!({}));
        assert!(!error, "{text}");
        assert_eq!(json_of(&text), json!({ "variables": ["tokengh"] }));
        assert!(!text.contains("1234") && !text.contains("secret") && !text.contains("plaintext"), "{text}");
    }
}

#[test]
fn hapus_workflow_wajib_persetujuan_dan_membersihkan_izin() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let created = json_of(&tool(root, "create_workflow", spec("Hapus aku", "echo", json!([]))).1);
    let id = created["id"].as_str().unwrap().to_string();
    let uuid = Uuid::parse_str(&id).unwrap();
    assert!(remote::load(root).unwrap().allows(uuid));

    // Tanpa persetujuan: ditolak, workflow tetap ada, pesan menyebut namanya.
    let (error, text) = tool(root, "delete_workflow", json!({ "id": id }));
    assert!(error && text.contains("Hapus aku"), "{text}");
    let (error, _) = tool(root, "delete_workflow", json!({ "id": id, "user_approved": false }));
    assert!(error);
    assert!(WorkflowStore::new(root).load(uuid).is_ok());

    // Workflow milik user yang tidak diizinkan tidak bisa dihapus dari jauh.
    let mut mine = Workflow::new_empty("Milik user");
    WorkflowStore::new(root).save(&mut mine).unwrap();
    let (error, _) = tool_as(root, Access::Remote, "delete_workflow", json!({ "id": mine.id, "user_approved": true }));
    assert!(error && WorkflowStore::new(root).load(mine.id).is_ok());

    // Disetujui: terhapus, dan izin jarak jauhnya ikut hilang.
    let (error, text) = tool_as(root, Access::Remote, "delete_workflow", json!({ "id": id, "user_approved": true }));
    assert!(!error, "{text}");
    assert!(WorkflowStore::new(root).load(uuid).is_err());
    assert!(!remote::load(root).unwrap().allows(uuid));
}

#[test]
fn user_menyetujui_lewat_chat_mengaktifkan_usulan_ai() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let created = json_of(&tool(root, "create_workflow", spec("Usulan", "echo", json!(["halo"]))).1);
    let id = created["id"].as_str().unwrap().to_string();

    let (error, text) = tool(root, "set_workflow_enabled", json!({ "id": id, "enabled": true, "user_approved": true }));
    assert!(!error, "{text}");
    let workflow = WorkflowStore::new(root).load(id.parse().unwrap()).unwrap();
    assert!(workflow.enabled && !workflow.pending_review);
    let (error, text) = tool(root, "run_workflow", json!({ "id": id }));
    assert!(!error, "{text}");

    // Diubah AI lagi: kembali nonaktif dan menunggu persetujuan.
    let mut body = spec("Usulan", "echo", json!(["halo2"]));
    body["id"] = json!(id);
    assert!(!tool(root, "update_workflow", body).0);
    let workflow = WorkflowStore::new(root).load(id.parse().unwrap()).unwrap();
    assert!(!workflow.enabled && workflow.pending_review);
}

fn uuid_nol() -> String {
    "00000000-0000-0000-0000-000000000000".into()
}

#[cfg(unix)]
mod unix {
    use super::*;

    fn run_approved(root: &Path, name: &str, command: &str, args: Value) -> (String, (bool, String)) {
        let id = json_of(&tool(root, "create_workflow", spec(name, command, args)).1)["id"].as_str().unwrap().to_string();
        user_approves(root, &id);
        let result = tool(root, "run_workflow", json!({ "id": id }));
        (id, result)
    }

    #[test]
    fn eksekusi_gagal_ditandai_error_dengan_node_exit_code_dan_stderr() {
        let tmp = tempfile::tempdir().unwrap();
        let (_, (error, text)) = run_approved(tmp.path(), "Gagal", "sh", json!(["-c", "echo oops-di-stderr >&2; exit 3"]));
        assert!(error, "eksekusi gagal harus isError=true");
        let run = json_of(&text);
        assert_eq!((run["status"].as_str(), run["failed_node"].as_str()), (Some("failed"), Some("Perintah")));
        let failed = run["steps"].as_array().unwrap().iter().find(|s| s["status"] == "failed").unwrap();
        assert_eq!(failed["node"], "Perintah");
        assert_eq!(failed["exit_code"], 3);
        assert_eq!(failed["stderr"], "oops-di-stderr");
        assert!(failed["error"].as_str().unwrap().contains("gagal"));
        assert!(failed.get("output").is_none());
    }

    #[test]
    fn eksekusi_berhasil_bukan_error_dan_output_panjang_dibatasi() {
        let tmp = tempfile::tempdir().unwrap();
        let script = "i=1; while [ $i -le 200 ]; do echo baris-$i; i=$((i+1)); done";
        let (id, (error, text)) = run_approved(tmp.path(), "Panjang", "sh", json!(["-c", script]));
        assert!(!error, "{text}");
        let run = json_of(&text);
        assert_eq!(run["status"], "success");
        let output = run["steps"][1]["output"].as_str().unwrap();
        assert!(output.contains("baris-1\n") && output.contains("baris-40") && !output.contains("baris-41\n"));
        assert!(output.contains("160 baris lainnya"), "{output}");

        // Riwayat lebih pendek dari hasil eksekusi, detailnya ada di get_run.
        let (_, history) = tool(tmp.path(), "workflow_history", json!({ "id": id }));
        let history = json_of(&history);
        let short = history[0]["steps"][1]["output"].as_str().unwrap();
        assert!(short.len() < output.len() && short.contains("194 baris lainnya"), "{short}");
        let run_id = history[0]["run_id"].as_str().unwrap();
        let (_, detail) = tool(tmp.path(), "get_run", json!({ "run_id": run_id }));
        assert!(json_of(&detail)["steps"][1]["output"].as_str().unwrap().contains("baris-40"));
    }

    #[test]
    fn riwayat_dibatasi_limit_dan_entities_telegram_dibuang() {
        let tmp = tempfile::tempdir().unwrap();
        let telegram = r#"{"ok":true,"result":{"message_id":7,"text":"halo","entities":[{"type":"bold","offset":0,"length":4}]}}"#;
        let (id, _) = run_approved(tmp.path(), "Telegram", "echo", json!([telegram]));
        for _ in 0..3 {
            tool(tmp.path(), "run_workflow", json!({ "id": id }));
        }
        let (_, one) = tool(tmp.path(), "workflow_history", json!({ "id": id, "limit": 2 }));
        let runs = json_of(&one);
        assert_eq!(runs.as_array().unwrap().len(), 2);
        let output = runs[0]["steps"][1]["output"].as_str().unwrap();
        assert!(output.contains("\"message_id\":7") && !output.contains("entities"), "{output}");
    }
}
