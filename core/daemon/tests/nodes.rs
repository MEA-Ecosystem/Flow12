//! Test node action lewat engine, jalan di Linux, macOS, dan Windows.

use flow12d::executor::{execute, DefaultRunner, Execution, Status};
use flow12d::model::{Node, NodeKind, NodePosition, Workflow};
use flow12d::variables::VariableStore;
use std::path::Path;

/// Menyusun node berurutan setelah trigger Manual lalu menjalankannya.
///
/// `VariableStore` sengaja dibuka di folder sementara terpisah untuk
/// setiap pemanggilan (bukan `data_dir()` di sistem) supaya test tidak
/// pernah menyentuh `variables.json` milik pengguna/runner CI yang
/// sesungguhnya.
fn jalankan(kinds: Vec<NodeKind>) -> Execution {
    let mut wf = Workflow::new_empty("Tes");
    let mut last = wf.entry_node.clone();
    for (i, kind) in kinds.into_iter().enumerate() {
        let id = i.to_string();
        wf.nodes.get_mut(&last).unwrap().next = Some(id.clone());
        wf.nodes.insert(
            id.clone(),
            Node {
                id: id.clone(),
                label: id.clone(),
                kind,
                next: None,
                position: NodePosition { x: 0.0, y: 0.0 },
                run: Default::default(),
            },
        );
        last = id;
    }
    let vars_tmp = tempfile::tempdir().unwrap();
    let runner = DefaultRunner::new(VariableStore::new(vars_tmp.path()));
    execute(&wf, &runner).unwrap()
}

fn teks(path: &Path) -> String {
    path.display().to_string()
}

fn output(run: &Execution) -> &str {
    assert_eq!(run.status, Status::Success, "{:?}", run.steps);
    &run.steps.last().unwrap().output
}

/// Perintah bawaan OS: `sh -c` di Unix, `cmd /C` di Windows.
fn shell(script: &str, working_dir: Option<String>) -> NodeKind {
    let (command, flag) = if cfg!(windows) {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    NodeKind::RunShellCommand {
        command: command.into(),
        args: vec![flag.into(), script.into()],
        working_dir,
    }
}

#[test]
fn tulis_list_baca_berantai() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("sub");
    let run = jalankan(vec![
        NodeKind::WriteFile {
            path: teks(&dir.join("a.txt")),
            content: "halo".into(),
        },
        NodeKind::ListFiles {
            path: teks(&dir),
            pattern: Some("*.txt".into()),
        },
        NodeKind::ReadFile {
            path: "{{prev.output}}".into(),
        },
    ]);
    assert_eq!(output(&run), "halo");
}

#[test]
fn list_files_menyaring_pola_dan_melewati_folder() {
    let tmp = tempfile::tempdir().unwrap();
    for nama in ["b.jpg", "a.jpg", "c.txt"] {
        std::fs::write(tmp.path().join(nama), "").unwrap();
    }
    std::fs::create_dir(tmp.path().join("d.jpg")).unwrap();

    let run = jalankan(vec![NodeKind::ListFiles {
        path: teks(tmp.path()),
        pattern: Some("*.jpg".into()),
    }]);
    let harap = [teks(&tmp.path().join("a.jpg")), teks(&tmp.path().join("b.jpg"))];
    assert_eq!(output(&run), harap.join("\n"));
}

#[test]
fn output_shell_diteruskan_ke_file() {
    let tmp = tempfile::tempdir().unwrap();
    let hasil = tmp.path().join("hasil.txt");
    let run = jalankan(vec![
        shell("echo halo", None),
        NodeKind::WriteFile {
            path: teks(&hasil),
            content: "[{{prev.output}}]".into(),
        },
    ]);
    output(&run);
    assert_eq!(std::fs::read_to_string(hasil).unwrap(), "[halo]");
}

#[test]
fn shell_memakai_working_dir() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("isi.txt"), "ada").unwrap();
    let script = if cfg!(windows) {
        "type isi.txt"
    } else {
        "cat isi.txt"
    };
    let run = jalankan(vec![shell(script, Some(teks(tmp.path())))]);
    assert_eq!(output(&run), "ada");
}

#[test]
fn exit_code_bukan_nol_dianggap_gagal() {
    let run = jalankan(vec![shell("exit 3", None)]);
    assert_eq!(run.status, Status::Failed);
    assert!(run.steps.last().unwrap().output.contains('3'));
}

#[test]
fn file_tidak_ada_dianggap_gagal() {
    let tmp = tempfile::tempdir().unwrap();
    let run = jalankan(vec![NodeKind::ReadFile {
        path: teks(&tmp.path().join("tidak-ada")),
    }]);
    assert_eq!(run.status, Status::Failed);
}

#[cfg(unix)]
#[test]
fn perintah_macet_dihentikan_dan_dicoba_ulang() {
    let mut wf = Workflow::new_empty("Tes");
    let node = wf.nodes.get_mut(&wf.entry_node).unwrap();
    node.kind = NodeKind::RunShellCommand {
        command: "sh".into(),
        args: vec!["-c".into(), "sleep 30".into()],
        working_dir: None,
    };
    node.run.timeout_secs = Some(1);
    node.run.retries = 1;

    let vars_tmp = tempfile::tempdir().unwrap();
    let runner = DefaultRunner::new(VariableStore::new(vars_tmp.path()));
    let started = std::time::Instant::now();
    let run = execute(&wf, &runner).unwrap();
    assert_eq!(run.status, Status::Failed);
    assert!(run.steps[0].output.contains("batas waktu"));
    assert!(run.steps[0].output.contains("dicoba ulang 1 kali"));
    assert!(started.elapsed().as_secs() < 15);
}
