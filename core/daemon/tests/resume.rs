use flow12d::daemon;
use flow12d::executor::{execute, DefaultRunner, Status};
use flow12d::model::{Node, NodeKind, Workflow};
use flow12d::storage::WorkflowStore;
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

#[test]
fn hanya_node_gagal_dan_sesudahnya_yang_diulang() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (count, source) = (root.join("hitung.txt"), root.join("sumber.txt"));
    let mut wf = Workflow::new_empty("uji");
    let nodes = [
        node("catat", NodeKind::AppendFile { path: count.display().to_string(), content: "x".into() }, Some("baca")),
        node("baca", NodeKind::ReadFile { path: source.display().to_string() }, None),
    ];
    wf.entry_node = "catat".into();
    wf.nodes = nodes.into_iter().map(|n| (n.id.clone(), n)).collect();
    WorkflowStore::new(root).save(&mut wf).unwrap();

    let first = execute(&wf, &DefaultRunner::new(VariableStore::new(root))).unwrap();
    assert_eq!(first.status, Status::Failed);
    daemon::record(root, &first);
    // Gagal lagi, lalu berhasil: input tetap ditemukan dari run lama.
    assert_eq!(daemon::resume(root, wf.id).unwrap().status, Status::Failed);
    std::fs::write(&source, "ada").unwrap();
    let last = daemon::resume(root, wf.id).unwrap();

    assert_eq!(last.status, Status::Success);
    assert_eq!(last.steps.len(), 1);
    assert_eq!(std::fs::read_to_string(&count).unwrap(), "x");
    assert!(daemon::resume(root, wf.id).is_err());
}
