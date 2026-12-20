//! Node SetVariable dan validasi isian node baru.

use flow12d::model::{Node, NodeKind, NodePosition, Workflow};
use flow12d::nodes;
use flow12d::variables::VariableStore;

fn store() -> (tempfile::TempDir, VariableStore) {
    let dir = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(dir.path());
    (dir, vars)
}

#[test]
fn set_variable_menulis_plaintext_dan_meneruskan_data() {
    let (_dir, vars) = store();
    let out = nodes::set_variable("HITUNG", "n={{prev.output}}", "5", &vars).unwrap();
    assert_eq!(out, "5");
    assert_eq!(vars.resolve("HITUNG").unwrap(), "n=5");
    let list = vars.list().unwrap();
    assert!(list.iter().any(|v| v.name == "HITUNG" && !v.is_secret));
}

#[test]
fn set_variable_menimpa_nilai_plaintext_lama() {
    let (_dir, vars) = store();
    nodes::set_variable("X", "1", "", &vars).unwrap();
    nodes::set_variable("X", "2", "", &vars).unwrap();
    assert_eq!(vars.resolve("X").unwrap(), "2");
}

#[test]
fn set_variable_menolak_nama_tidak_valid_dan_nilai_terlalu_panjang() {
    let (_dir, vars) = store();
    assert!(nodes::set_variable("1salah", "x", "", &vars).is_err());
    assert!(nodes::set_variable("a b", "x", "", &vars).is_err());
    let panjang = "x".repeat(100_001);
    assert!(nodes::set_variable("OK", &panjang, "", &vars).is_err());
}

fn simpul(kind: NodeKind) -> Workflow {
    let mut wf = Workflow::new_empty("Tes");
    wf.nodes.clear();
    wf.entry_node = "t".into();
    wf.nodes.insert(
        "t".into(),
        Node {
            id: "t".into(),
            label: "t".into(),
            kind,
            next: None,
            position: NodePosition { x: 0.0, y: 0.0 },
            run: Default::default(),
        },
    );
    wf
}

#[test]
fn validasi_webhook_wajib_path_benar_dan_kunci() {
    let ok = |p: &str, s: &str| {
        simpul(NodeKind::TriggerWebhook { path: p.into(), secret_var: s.into() })
            .validate()
            .is_ok()
    };
    assert!(ok("deploy", "HOOK_KEY"));
    assert!(!ok("Deploy", "HOOK_KEY"));
    assert!(!ok("a/b", "HOOK_KEY"));
    assert!(!ok("deploy", "  "));
}

#[test]
fn validasi_set_variable_menolak_nama_buruk() {
    let wf = |n: &str| simpul(NodeKind::SetVariable { name: n.into(), value: "x".into() });
    assert!(wf("BAIK_1").validate().is_ok());
    assert!(wf("9x").validate().is_err());
    assert!(wf("").validate().is_err());
}

#[test]
fn node_baru_bisa_dibaca_dari_json() {
    let json = r#"[
      {"type":"TriggerWebhook","path":"a","secret_var":"K"},
      {"type":"Notify","title":"Hai","message":"{{prev.output}}"},
      {"type":"SetVariable","name":"V","value":"1"},
      {"type":"TryCatch","body":"x","on_error":null}
    ]"#;
    let kinds: Vec<NodeKind> = serde_json::from_str(json).unwrap();
    let names: Vec<_> = kinds.iter().map(|k| k.type_name()).collect();
    assert_eq!(names, ["TriggerWebhook", "Notify", "SetVariable", "TryCatch"]);
}
