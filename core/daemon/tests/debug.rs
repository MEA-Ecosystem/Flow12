use flow12d::debug::Session;
use flow12d::model::{Node, NodeKind, Workflow};

fn node(id: &str, template: &str, next: Option<&str>) -> Node {
    let mut wf = Workflow::new_empty("x");
    let mut node = wf.nodes.remove(&wf.entry_node).unwrap();
    node.id = id.into();
    node.label = id.into();
    node.kind = NodeKind::Template { template: template.into() };
    node.next = next.map(Into::into);
    node
}

fn workflow() -> Workflow {
    let mut wf = Workflow::new_empty("uji");
    let nodes = [node("a", "satu", Some("b")), node("b", "[{{prev.output}}]", Some("c")), node("c", "({{prev.output}})", None)];
    wf.entry_node = "a".into();
    wf.nodes = nodes.into_iter().map(|n| (n.id.clone(), n)).collect();
    wf
}

#[test]
fn langkah_demi_langkah_dan_input_bisa_diubah() {
    let dir = tempfile::tempdir().unwrap();
    let (session, state) = Session::start(dir.path(), &workflow(), vec![], false, false).unwrap();
    assert_eq!(state.node_id.as_deref(), Some("a"));

    let state = session.advance(false, None, vec![]).unwrap();
    assert_eq!((state.node_id.as_deref(), state.input.as_str()), (Some("b"), "satu"));

    let state = session.advance(true, Some("ubah".into()), vec![]).unwrap();
    assert!(!state.paused);
    assert_eq!(state.steps.last().unwrap().output, "([ubah])");
}

#[test]
fn breakpoint_dan_membuang_sesi() {
    let dir = tempfile::tempdir().unwrap();
    let (session, state) = Session::start(dir.path(), &workflow(), vec!["c".into()], false, false).unwrap();
    assert_eq!(state.node_id.as_deref(), Some("c"));
    assert_eq!(state.steps.len(), 2);
    drop(session);
}

#[test]
fn asli_menulis_file_dan_stop_mencegah_langkah_berikutnya() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("hasil.txt");
    let mut wf = workflow();
    wf.nodes.get_mut("c").unwrap().kind =
        NodeKind::WriteFile { path: target.display().to_string(), content: "isi".into() };

    let (session, _) = Session::start(dir.path(), &wf, vec![], true, false).unwrap();
    session.stopper().store(true, std::sync::atomic::Ordering::SeqCst);
    session.advance(true, None, vec![]).unwrap();
    assert!(!target.exists());

    let (session, _) = Session::start(dir.path(), &wf, vec!["c".into()], true, false).unwrap();
    assert!(!target.exists());
    session.advance(true, None, vec![]).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "isi");
}
