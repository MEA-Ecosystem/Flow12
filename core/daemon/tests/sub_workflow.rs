//! Test node SubWorkflow lewat runner bawaan dan file workflow di disk:
//! anak dibaca dari file aslinya, jadi mengedit anak langsung berlaku di induk.

use flow12d::executor::{execute_with, DefaultRunner, Execution, Status};
use flow12d::model::{Node, NodeKind, NodePosition, ScriptLanguage, Workflow};
use flow12d::storage::{StorageError, WorkflowStore};
use flow12d::variables::VariableStore;

fn simpul(id: &str, kind: NodeKind, next: Option<&str>) -> Node {
    Node {
        id: id.to_string(),
        label: id.to_string(),
        kind,
        next: next.map(str::to_string),
        position: NodePosition { x: 0.0, y: 0.0 },
        run: Default::default(),
    }
}

fn js(expression: &str) -> NodeKind {
    NodeKind::Transform {
        expression: expression.to_string(),
        language: ScriptLanguage::Javascript,
    }
}

/// Workflow `nama`: trigger lalu satu Transform `expression`.
fn dengan_transform(nama: &str, expression: &str) -> Workflow {
    let mut wf = Workflow::new_empty(nama);
    wf.nodes.clear();
    wf.entry_node = "t".into();
    for node in [
        simpul("t", NodeKind::TriggerManual, Some("x")),
        simpul("x", js(expression), None),
    ] {
        wf.nodes.insert(node.id.clone(), node);
    }
    wf
}

/// Induk: trigger -> panggil `anak` -> Transform akhir yang menambah "!".
fn induk_memanggil(anak: &Workflow) -> Workflow {
    let mut wf = Workflow::new_empty("Induk");
    wf.nodes.clear();
    wf.entry_node = "t".into();
    for node in [
        simpul("t", NodeKind::TriggerManual, Some("s")),
        simpul("s", NodeKind::SubWorkflow { workflow_id: anak.id }, Some("z")),
        simpul("z", js("prev + '!'"), None),
    ] {
        wf.nodes.insert(node.id.clone(), node);
    }
    wf
}

fn jalankan(root: &std::path::Path, wf: &Workflow, input: &str) -> Execution {
    let runner = DefaultRunner::new(VariableStore::new(root));
    execute_with(wf, &runner, input).unwrap()
}

fn hasil(run: &Execution) -> &str {
    assert_eq!(run.status, Status::Success, "{:?}", run.steps);
    &run.steps.last().unwrap().output
}

#[test]
fn induk_menjalankan_anak_dari_file_dan_langsung_ikut_perubahan_anak() {
    let tmp = tempfile::tempdir().unwrap();
    let store = WorkflowStore::new(tmp.path());

    let mut anak = dengan_transform("Anak", "prev.toUpperCase()");
    let mut induk = induk_memanggil(&anak);
    store.save_for_user(&mut anak).unwrap();
    store.save_for_user(&mut induk).unwrap();

    let run = jalankan(tmp.path(), &induk, "halo");
    assert_eq!(hasil(&run), "HALO!");
    let labels: Vec<&str> = run.steps.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["t", "Anak › t", "Anak › x", "s", "z"]);

    // Anak diedit di file aslinya; file induk tidak disentuh sama sekali.
    let mut anak_baru = store.load(anak.id).unwrap();
    anak_baru.nodes.get_mut("x").unwrap().kind = js("prev + prev");
    store.save_for_user(&mut anak_baru).unwrap();

    let run = jalankan(tmp.path(), &store.load(induk.id).unwrap(), "ha");
    assert_eq!(hasil(&run), "haha!");
}

#[test]
fn anak_yang_dihapus_membuat_induk_gagal_dengan_pesan_jelas() {
    let tmp = tempfile::tempdir().unwrap();
    let store = WorkflowStore::new(tmp.path());
    let mut anak = dengan_transform("Anak", "prev");
    let induk = induk_memanggil(&anak);
    store.save_for_user(&mut anak).unwrap();
    store.delete(anak.id).unwrap();

    let run = jalankan(tmp.path(), &induk, "x");
    assert_eq!(run.status, Status::Failed);
    let sub = run.steps.iter().find(|s| s.node_id == "s").unwrap();
    assert!(sub.output.contains("tidak ditemukan"), "{}", sub.output);
}

#[test]
fn anak_buatan_ai_belum_diperiksa_tidak_dijalankan_induk() {
    let tmp = tempfile::tempdir().unwrap();
    let store = WorkflowStore::new(tmp.path());
    let mut anak = dengan_transform("Anak", "prev");
    store.save_for_ai(&mut anak).unwrap();
    let induk = induk_memanggil(&anak);

    let run = jalankan(tmp.path(), &induk, "x");
    assert_eq!(run.status, Status::Failed);
    let sub = run.steps.iter().find(|s| s.node_id == "s").unwrap();
    assert!(sub.output.contains("belum kamu periksa"), "{}", sub.output);

    // Setelah user memeriksa dan menyimpannya dari aplikasi, anak boleh jalan.
    let mut diperiksa = store.load(anak.id).unwrap();
    diperiksa.enabled = true;
    store.save_for_user(&mut diperiksa).unwrap();
    assert_eq!(hasil(&jalankan(tmp.path(), &induk, "x")), "x!");
}

#[test]
fn anak_boleh_nonaktif_karena_hanya_dipanggil_bukan_dijadwalkan() {
    let tmp = tempfile::tempdir().unwrap();
    let store = WorkflowStore::new(tmp.path());
    let mut anak = dengan_transform("Anak", "prev + '?'");
    anak.enabled = false;
    let mut induk = induk_memanggil(&anak);
    store.save_for_user(&mut anak).unwrap();
    store.save_for_user(&mut induk).unwrap();

    assert_eq!(hasil(&jalankan(tmp.path(), &induk, "x")), "x?!");
}

#[test]
fn putaran_antar_workflow_ditolak_saat_disimpan() {
    let tmp = tempfile::tempdir().unwrap();
    let store = WorkflowStore::new(tmp.path());

    let mut b = dengan_transform("B", "prev");
    let mut a = induk_memanggil(&b);
    a.name = "A".into();
    store.save_for_user(&mut b).unwrap();
    store.save_for_user(&mut a).unwrap();

    // Sekarang B diubah memanggil A: menutup putaran A -> B -> A.
    let mut b_baru = induk_memanggil(&a);
    b_baru.id = b.id;
    b_baru.name = "B".into();
    let err = store.save_for_user(&mut b_baru).unwrap_err();
    assert!(matches!(err, StorageError::Invalid(_)), "{err}");
    assert!(err.to_string().contains("B → A → B"), "{err}");
}

#[test]
fn anak_yang_masih_dipakai_tidak_bisa_dihapus() {
    let tmp = tempfile::tempdir().unwrap();
    let store = WorkflowStore::new(tmp.path());
    let mut anak = dengan_transform("Anak", "prev");
    let mut induk = induk_memanggil(&anak);
    store.save_for_user(&mut anak).unwrap();
    store.save_for_user(&mut induk).unwrap();

    let err = store.delete_checked(anak.id).unwrap_err();
    assert!(err.to_string().contains("Induk"), "{err}");
    assert!(store.load(anak.id).is_ok());
}
