//! Test node alur (Delay, Switch, ForEach, Parallel) lewat runner bawaan.

use flow12d::executor::{execute_with, DefaultRunner, Execution, Status};
use flow12d::model::{Node, NodeKind, NodePosition, ScriptLanguage, SwitchCase, Workflow};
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

/// Transform JavaScript dengan ekspresi `expression`.
fn js(expression: &str) -> NodeKind {
    NodeKind::Transform {
        expression: expression.to_string(),
        language: ScriptLanguage::Javascript,
    }
}

fn jalankan(entry: &str, nodes: Vec<Node>, input: &str) -> Execution {
    let mut wf = Workflow::new_empty("Tes");
    wf.nodes.clear();
    wf.entry_node = entry.to_string();
    for node in nodes {
        wf.nodes.insert(node.id.clone(), node);
    }
    let vars_tmp = tempfile::tempdir().unwrap();
    let runner = DefaultRunner::new(VariableStore::new(vars_tmp.path()));
    execute_with(&wf, &runner, input).unwrap()
}

fn hasil(run: &Execution) -> &str {
    assert_eq!(run.status, Status::Success, "{:?}", run.steps);
    &run.steps.last().unwrap().output
}

fn switch_wf() -> Vec<Node> {
    vec![
        simpul(
            "t",
            NodeKind::TriggerManual,
            Some("s"),
        ),
        simpul(
            "s",
            NodeKind::Switch {
                expression: "json ? json.tipe : prev".into(),
                cases: vec![
                    SwitchCase {
                        value: "a".into(),
                        next: Some("na".into()),
                    },
                    SwitchCase {
                        value: "b".into(),
                        next: Some("nb".into()),
                    },
                ],
                default: Some("nd".into()),
            },
            None,
        ),
        simpul("na", js("'jalur A: ' + prev.length"), None),
        simpul("nb", js("'jalur B'"), None),
        simpul("nd", js("'jalur default'"), None),
    ]
}

#[test]
fn switch_memilih_jalur_dari_teks() {
    assert_eq!(hasil(&jalankan("t", switch_wf(), "b")), "jalur B");
}

#[test]
fn switch_memilih_jalur_dari_json() {
    let run = jalankan("t", switch_wf(), r#"{"tipe":"a"}"#);
    assert_eq!(hasil(&run), "jalur A: 12");
}

#[test]
fn switch_tanpa_kecocokan_memakai_default() {
    assert_eq!(hasil(&jalankan("t", switch_wf(), "zzz")), "jalur default");
}

#[test]
fn switch_tanpa_default_dan_tanpa_kecocokan_berhenti() {
    let mut nodes = switch_wf();
    if let NodeKind::Switch { default, .. } = &mut nodes[1].kind {
        *default = None;
    }
    let run = jalankan("t", nodes, "zzz");
    assert_eq!(hasil(&run), "zzz");
    assert_eq!(run.steps.len(), 2);
}

#[test]
fn delay_meneruskan_data_apa_adanya() {
    let run = jalankan(
        "t",
        vec![
            simpul("t", NodeKind::TriggerManual, Some("d")),
            simpul("d", NodeKind::Delay { seconds: 0 }, None),
        ],
        "halo",
    );
    assert_eq!(hasil(&run), "halo");
}

fn foreach_wf(concurrency: u8) -> Vec<Node> {
    vec![
        simpul("t", NodeKind::TriggerManual, Some("f")),
        simpul(
            "f",
            NodeKind::ForEach {
                body: Some("kali".into()),
                concurrency,
            },
            Some("jumlah"),
        ),
        simpul("kali", js("String(Number(prev) * 2)"), None),
        simpul("jumlah", js("String(json.reduce((a, b) => a + b, 0))"), None),
    ]
}

#[test]
fn foreach_mengolah_tiap_item_lalu_lanjut_dengan_hasil_gabungan() {
    let run = jalankan("t", foreach_wf(1), "[1,2,3]");
    // 2 + 4 + 6
    assert_eq!(hasil(&run), "12");
}

#[test]
fn foreach_bersamaan_hasilnya_sama() {
    let run = jalankan("t", foreach_wf(4), "[1,2,3,4,5,6,7,8]");
    // 2 * (1 + ... + 8)
    assert_eq!(hasil(&run), "72");
}

#[test]
fn foreach_memakai_satu_item_per_baris_kalau_bukan_array() {
    let run = jalankan("t", foreach_wf(2), "10\n20\n");
    assert_eq!(hasil(&run), "60");
}

#[test]
fn parallel_menggabungkan_hasil_tiap_jalur() {
    let run = jalankan(
        "t",
        vec![
            simpul("t", NodeKind::TriggerManual, Some("p")),
            simpul(
                "p",
                NodeKind::Parallel {
                    branches: vec!["a".into(), "b".into()],
                },
                Some("gabung"),
            ),
            simpul("a", js("prev + '-a'"), None),
            simpul("b", js("prev + '-b'"), None),
            simpul("gabung", js("json.join('|')"), None),
        ],
        "x",
    );
    assert_eq!(hasil(&run), "x-a|x-b");
}

#[test]
fn parallel_bisa_punya_rantai_panjang_per_jalur() {
    let run = jalankan(
        "t",
        vec![
            simpul("t", NodeKind::TriggerManual, Some("p")),
            simpul(
                "p",
                NodeKind::Parallel {
                    branches: vec!["a1".into(), "b1".into()],
                },
                None,
            ),
            simpul("a1", js("prev + '1'"), Some("a2")),
            simpul("a2", js("prev + '2'"), None),
            simpul("b1", js("prev + 'x'"), None),
        ],
        "m",
    );
    assert_eq!(hasil(&run), r#"["m12","mx"]"#);
}
