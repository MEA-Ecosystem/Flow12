//! Node prioritas menengah: Regex, Archive, validasi isian.

use flow12d::model::{ArchiveMode, Node, NodeKind, NodePosition, RegexMode, Workflow};
use flow12d::nodes;
use flow12d::variables::VariableStore;
use std::io::Write;

fn vars() -> (tempfile::TempDir, VariableStore) {
    let dir = tempfile::tempdir().unwrap();
    let v = VariableStore::new(dir.path());
    (dir, v)
}

fn rx(mode: RegexMode, pattern: &str, repl: &str, group: u8, text: &str) -> Result<String, String> {
    let (_d, v) = vars();
    nodes::regex_node(mode, pattern, repl, group, None, text, &v)
}

#[test]
fn regex_find_all_replace_test() {
    assert_eq!(rx(RegexMode::Find, r"\d+", "", 0, "id: 42, 7").unwrap(), "42");
    assert_eq!(rx(RegexMode::Find, r"id: (\d+)", "", 1, "id: 42").unwrap(), "42");
    assert_eq!(rx(RegexMode::Find, r"\d+", "", 0, "tanpa angka").unwrap(), "");
    assert_eq!(rx(RegexMode::All, r"\d+", "", 0, "id: 42, 7").unwrap(), r#"["42","7"]"#);
    assert_eq!(rx(RegexMode::Replace, r"(\w+)@x", "$1@y", 0, "a@x b@x").unwrap(), "a@y b@y");
    assert_eq!(rx(RegexMode::Test, r"^ok$", "", 0, "ok").unwrap(), "true");
    assert_eq!(rx(RegexMode::Test, r"^ok$", "", 0, "no").unwrap(), "false");
}

#[test]
fn regex_error_jelas_dan_tahan_pola_berat() {
    assert!(rx(RegexMode::Find, "(", "", 0, "x").unwrap_err().contains("tidak valid"));
    assert!(rx(RegexMode::Find, r"\d", "", 3, "1").unwrap_err().contains("grup"));
    // Pola klasik pemicu ReDoS selesai cepat karena mesinnya linear.
    let teks = "a".repeat(50_000);
    assert_eq!(rx(RegexMode::Test, "(a+)+$", "", 0, &teks).unwrap(), "true");
}

#[test]
fn regex_input_memakai_template() {
    let (_d, v) = vars();
    let out = nodes::regex_node(RegexMode::Find, r"\d+", "", 0, Some("n={{prev.output}}"), "99", &v).unwrap();
    assert_eq!(out, "99");
}

#[test]
fn archive_zip_lalu_unzip_mengembalikan_isi() {
    let (_d, v) = vars();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("sumber");
    std::fs::create_dir_all(src.join("sub")).unwrap();
    std::fs::write(src.join("a.txt"), "halo").unwrap();
    std::fs::write(src.join("sub/b.txt"), "dunia").unwrap();
    let zip = dir.path().join("keluar/hasil.zip");
    let out = nodes::archive(ArchiveMode::Zip, src.to_str().unwrap(), zip.to_str().unwrap(), "", &v).unwrap();
    assert!(out.ends_with("hasil.zip"));

    let dest = dir.path().join("pulih");
    nodes::archive(ArchiveMode::Unzip, zip.to_str().unwrap(), dest.to_str().unwrap(), "", &v).unwrap();
    assert_eq!(std::fs::read_to_string(dest.join("a.txt")).unwrap(), "halo");
    assert_eq!(std::fs::read_to_string(dest.join("sub/b.txt")).unwrap(), "dunia");
}

#[test]
fn archive_menolak_zip_di_dalam_folder_sumber() {
    let (_d, v) = vars();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("s");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.txt"), "x").unwrap();
    let zip = src.join("dalam.zip");
    let err = nodes::archive(ArchiveMode::Zip, src.to_str().unwrap(), zip.to_str().unwrap(), "", &v).unwrap_err();
    assert!(err.contains("di dalam folder"), "{err}");
}

#[test]
fn archive_unzip_menolak_zip_slip() {
    let (_d, v) = vars();
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("jahat.zip");
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(file);
        w.start_file("../kabur.txt", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"jahat").unwrap();
        w.finish().unwrap();
    }
    let dest = dir.path().join("tujuan");
    let err = nodes::archive(ArchiveMode::Unzip, zip_path.to_str().unwrap(), dest.to_str().unwrap(), "", &v).unwrap_err();
    assert!(err.contains("keluar dari folder"), "{err}");
    assert!(!dir.path().join("kabur.txt").exists());
}

fn wf(kind: NodeKind) -> Workflow {
    let mut w = Workflow::new_empty("Tes");
    w.nodes.clear();
    w.entry_node = "t".into();
    w.nodes.insert(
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
    w
}

#[test]
fn validasi_isian_node_menengah() {
    let regex = |p: &str| wf(NodeKind::Regex { mode: RegexMode::Find, pattern: p.into(), replacement: String::new(), group: 0, input: None });
    assert!(regex(r"\d+").validate().is_ok());
    assert!(regex("(").validate().is_err());
    assert!(regex("").validate().is_err());

    let arc = |s: &str, d: &str| wf(NodeKind::Archive { mode: ArchiveMode::Zip, source: s.into(), dest: d.into() });
    assert!(arc("a", "b.zip").validate().is_ok());
    assert!(arc("", "b.zip").validate().is_err());

    let wh = |c: &str, m: u32, i: u64| wf(NodeKind::While { condition: c.into(), body: None, max_iterations: m, interval_secs: i });
    assert!(wh("true", 5, 0).validate().is_ok());
    assert!(wh("", 5, 0).validate().is_err());
    assert!(wh("true", 0, 0).validate().is_err());
    assert!(wh("true", 1001, 0).validate().is_err());
    assert!(wh("true", 5, 3601).validate().is_err());
}

#[test]
fn node_menengah_bisa_dibaca_dari_json_dengan_bawaan() {
    let json = r#"[
      {"type":"Log","message":"x"},
      {"type":"Regex","pattern":"a"},
      {"type":"Template","template":"t"},
      {"type":"Archive","mode":"unzip","source":"a","dest":"b"},
      {"type":"Clipboard","mode":"read"},
      {"type":"While","condition":"true","body":null}
    ]"#;
    let kinds: Vec<NodeKind> = serde_json::from_str(json).unwrap();
    let names: Vec<_> = kinds.iter().map(|k| k.type_name()).collect();
    assert_eq!(names, ["Log", "Regex", "Template", "Archive", "Clipboard", "While"]);
    match &kinds[5] {
        NodeKind::While { max_iterations, interval_secs, .. } => assert_eq!((*max_iterations, *interval_secs), (100, 0)),
        _ => unreachable!(),
    }
}
