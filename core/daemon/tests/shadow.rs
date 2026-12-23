use flow12d::executor::Status;
use flow12d::model::{Node, NodeKind, Workflow};
use flow12d::shadow;
use flow12d::variables::VariableStore;

fn node(id: &str, kind: NodeKind, next: Option<&str>) -> Node {
    let mut wf = Workflow::new_empty("x");
    let mut node = wf.nodes.remove(&wf.entry_node).unwrap();
    node.id = id.into();
    node.label = id.into();
    node.kind = kind;
    node.next = next.map(Into::into);
    node
}

fn workflow(nodes: Vec<Node>) -> Workflow {
    let mut wf = Workflow::new_empty("uji");
    wf.entry_node = nodes[0].id.clone();
    wf.nodes = nodes.into_iter().map(|n| (n.id.clone(), n)).collect();
    wf
}

#[test]
fn efek_hanya_disimulasikan_dan_variabel_tidak_tersimpan() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("hasil.txt").display().to_string();
    let wf = workflow(vec![
        node("set", NodeKind::SetVariable { name: "NAMA".into(), value: "Kudo".into() }, Some("tulis")),
        node("tulis", NodeKind::WriteFile { path: target.clone(), content: "halo {{var.NAMA}}".into() }, None),
    ]);

    let report = shadow::run(dir.path(), &wf, &[], "", false).unwrap();

    assert_eq!(report.status, Status::Success);
    assert!(report.steps[1].plan.as_deref().unwrap().ends_with("halo Kudo"));
    assert!(!std::path::Path::new(&target).exists());
    assert!(VariableStore::new(dir.path()).list().unwrap().is_empty());
}

#[test]
fn pilihan_node_dan_baca_file_disimulasikan() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rahasia.txt");
    std::fs::write(&file, "isi asli").unwrap();
    let wf = workflow(vec![
        node("baca", NodeKind::ReadFile { path: file.display().to_string() }, Some("cetak")),
        node("cetak", NodeKind::Template { template: "[{{prev.output}}]".into() }, None),
    ]);
    let pick = ["cetak".to_string(), "baca".to_string()];

    let real = shadow::run(dir.path(), &wf, &pick, "", false).unwrap();
    assert_eq!(real.steps[1].output, "[isi asli]");

    let hidden = shadow::run(dir.path(), &wf, &pick, "", true).unwrap();
    assert!(hidden.steps.iter().all(|s| !s.output.contains("isi asli")));

    assert!(shadow::run(dir.path(), &wf, &["hantu".to_string()], "", false).is_err());
}

fn tool(root: &std::path::Path, name: &str) -> String {
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{{}}}}}}"#
    );
    flow12d::mcp::handle(root, &line).unwrap().to_string()
}

#[test]
fn mcp_terkunci_selama_mode_bayangan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let locked = |name: &str| tool(root, name).contains("mode bayangan");

    tool(root, "shadow_open");
    assert!(locked("run_workflow"));
    assert!(!tool(root, "list_workflows").contains("terkunci"));
    tool(root, "shadow_close");
    assert!(!locked("run_workflow"));

    shadow::set_gui(root, true).unwrap();
    assert!(locked("run_workflow"));
    tool(root, "shadow_close");
    assert!(locked("run_workflow"), "AI tidak boleh membuka kunci milik user");
    shadow::set_gui(root, false).unwrap();
    assert!(!locked("run_workflow"));
}
