//! Test node HTTP Request, Condition, dan Transform lewat engine.

use flow12d::executor::{execute, DefaultRunner, Execution, Status};
use flow12d::model::{HttpMethod, Node, NodeKind, NodePosition, Workflow};
use flow12d::variables::VariableStore;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

fn node(id: &str, kind: NodeKind, next: Option<&str>) -> (String, Node) {
    let node = Node {
        id: id.into(),
        label: id.into(),
        kind,
        next: next.map(String::from),
        position: NodePosition { x: 0.0, y: 0.0 },
        run: Default::default(),
    };
    (id.into(), node)
}

/// `VariableStore` di folder sementara terpisah per pemanggilan, supaya
/// test tidak menyentuh `variables.json` sungguhan milik pengguna/runner.
fn jalankan(entry: &str, nodes: Vec<(String, Node)>) -> Execution {
    let mut wf = Workflow::new_empty("Tes");
    wf.nodes = nodes.into_iter().collect();
    wf.entry_node = entry.into();
    let vars_tmp = tempfile::tempdir().unwrap();
    let runner = DefaultRunner::new(VariableStore::new(vars_tmp.path()));
    execute(&wf, &runner).unwrap()
}

fn transform(expression: &str) -> NodeKind {
    NodeKind::Transform {
        language: Default::default(),
        expression: expression.into(),
    }
}

fn http(url: String, method: HttpMethod, body: Option<&str>) -> NodeKind {
    NodeKind::HttpRequest {
        url,
        method,
        headers: HashMap::new(),
        body: body.map(String::from),
    }
}

/// Server lokal sekali pakai: membalas `status` dengan isi body request.
fn server_gema(status: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap();
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        stream.write_all(&body).unwrap();
    });
    url
}

#[test]
fn http_mengirim_output_sebelumnya_dan_hasilnya_diolah() {
    let url = server_gema("200 OK");
    let run = jalankan(
        "a",
        vec![
            node("a", transform("'Evan'"), Some("b")),
            node(
                "b",
                http(url, HttpMethod::Post, Some(r#"{"nama":"{{prev.output}}"}"#)),
                Some("c"),
            ),
            node("c", transform("json.nama.toUpperCase()"), None),
        ],
    );
    assert_eq!(run.status, Status::Success, "{:?}", run.steps);
    assert_eq!(run.steps[2].output, "EVAN");
}

#[test]
fn http_status_error_dianggap_gagal() {
    let url = server_gema("404 Not Found");
    let run = jalankan("a", vec![node("a", http(url, HttpMethod::Get, None), None)]);
    assert_eq!(run.status, Status::Failed);
    assert!(run.steps[0].output.contains("404"));
}

#[test]
fn condition_memilih_cabang_dan_meneruskan_data() {
    for (angka, cabang) in [("10", "ya"), ("1", "tidak")] {
        let run = jalankan(
            "a",
            vec![
                node("a", transform(&format!("'{angka}'")), Some("cek")),
                node(
                    "cek",
                    NodeKind::Condition {
                        expression: "Number(prev) > 5".into(),
                        on_true: Some("ya".into()),
                        on_false: Some("tidak".into()),
                    },
                    None,
                ),
                node("ya", transform("'ya:' + prev"), None),
                node("tidak", transform("'tidak:' + prev"), None),
            ],
        );
        assert_eq!(run.steps.last().unwrap().output, format!("{cabang}:{angka}"));
    }
}

#[test]
fn transform_selain_string_jadi_json() {
    let run = jalankan("a", vec![node("a", transform("[1, 2].map(n => n * 2)"), None)]);
    assert_eq!(run.steps[0].output, "[2,4]");
}

#[test]
fn script_yang_salah_atau_berputar_dianggap_gagal() {
    for expression in ["json.tidak.ada", "while (true) {}", "undefined"] {
        let run = jalankan("a", vec![node("a", transform(expression), None)]);
        assert_eq!(run.status, Status::Failed, "{expression}");
    }
}
