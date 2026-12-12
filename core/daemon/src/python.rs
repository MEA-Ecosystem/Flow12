//! Node Transform berbahasa Python, dijalankan lewat Python 3 milik user.
//!
//! Di dalam skrip tersedia `prev` (teks) dan `json` (`prev` yang sudah
//! di-parse, atau `None`), sama seperti versi JavaScript. Hasilnya adalah nilai
//! expression di baris terakhir. Data dikirim lewat stdin, tidak disisipkan
//! ke kode.

use std::io::{ErrorKind, Write};
use std::process::{Child, Command, Stdio};

/// Kode keluar yang dipakai pembungkus saat skrip melewati batas waktu.
const TIMEOUT_EXIT: i32 = 124;

#[cfg(windows)]
const INTERPRETERS: &[&str] = &["py", "python"];
#[cfg(not(windows))]
const INTERPRETERS: &[&str] = &["python3"];

/// `print()` dialihkan ke stderr supaya stdout hanya berisi hasil.
const WRAPPER: &str = r#"
import ast, json as _json, os, sys, threading

timer = threading.Timer(60, os._exit, (124,))
timer.daemon = True
timer.start()

prev = sys.stdin.buffer.read().decode("utf-8")
try:
    parsed = _json.loads(prev)
except ValueError:
    parsed = None
scope = {"prev": prev, "json": parsed}

stdout = sys.stdout
sys.stdout = sys.stderr
tree = ast.parse(sys.argv[1])
if not tree.body or not isinstance(tree.body[-1], ast.Expr):
    sys.exit("baris terakhir harus berupa expression (nilai hasil)")
last = ast.Expression(tree.body.pop().value)
exec(compile(tree, "transform", "exec"), scope)
value = eval(compile(last, "transform", "eval"), scope)
if value is None:
    sys.exit("expression Transform tidak menghasilkan nilai")
text = value if isinstance(value, str) else _json.dumps(value, ensure_ascii=False)
stdout.buffer.write(text.encode("utf-8"))
"#;

fn spawn(code: &str) -> Result<Child, String> {
    for program in INTERPRETERS {
        let mut command = Command::new(program);
        command
            .args(["-X", "utf8", "-c", WRAPPER, code])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Tanpa jendela konsol saat daemon dijalankan aplikasi desktop.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        match command.spawn() {
            Ok(child) => return Ok(child),
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("gagal menjalankan Python: {e}")),
        }
    }
    Err("Python 3 tidak ditemukan. Pasang Python 3, atau pakai JavaScript.".to_string())
}

/// String dikembalikan apa adanya; nilai lain diubah jadi JSON.
pub fn transform(code: &str, prev: &str) -> Result<String, String> {
    let mut child = spawn(code)?;
    // Pembungkus membaca seluruh stdin sebelum menulis apa pun, jadi tidak
    // bisa saling tunggu. Gagal menulis berarti Python sudah keluar; sebabnya
    // terbaca dari stderr di bawah.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prev.as_bytes());
    }
    let result = child
        .wait_with_output()
        .map_err(|e| format!("gagal menunggu Python: {e}"))?;

    if result.status.code() == Some(TIMEOUT_EXIT) {
        return Err("skrip Python melewati batas waktu 60 detik".to_string());
    }
    if !result.status.success() {
        return Err(format!(
            "Python error: {}",
            String::from_utf8_lossy(&result.stderr).trim_end()
        ));
    }
    String::from_utf8(result.stdout).map_err(|e| format!("output Python bukan UTF-8: {e}"))
}
