//! Implementasi node action: Shell Command serta Baca, Tulis, dan List File.

use crate::executor::render;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Mengisi `{{prev.output}}` lalu membuka awalan `~` ke folder home.
fn resolve(template: &str, prev: &str) -> PathBuf {
    let path = render(template, prev);
    let rest = match path.strip_prefix('~') {
        Some("") => Some(""),
        Some(rest) => rest.strip_prefix(['/', '\\']),
        None => None,
    };
    match (rest, directories::BaseDirs::new()) {
        (Some(rest), Some(dirs)) => dirs.home_dir().join(rest),
        _ => PathBuf::from(path),
    }
}

/// Menjalankan program langsung (tanpa shell), jadi isi `{{prev.output}}`
/// di argumen tidak pernah ditafsirkan sebagai perintah tambahan.
/// Output = stdout tanpa baris baru di akhir.
pub fn run_command(
    command: &str,
    args: &[String],
    working_dir: Option<&str>,
    prev: &str,
    timeout_secs: Option<u64>,
) -> Result<String, String> {
    let mut process = Command::new(command);
    process
        .args(args.iter().map(|arg| render(arg, prev)))
        .stdin(Stdio::null());
    // Tanpa ini, tiap program memunculkan jendela konsol saat daemon
    // dijalankan oleh aplikasi desktop.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut process, 0x0800_0000);
    if let Some(dir) = working_dir {
        process.current_dir(resolve(dir, prev));
    }

    // Grup proses sendiri, supaya anak prosesnya ikut dimatikan saat timeout.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut process, 0);

    let fail = |e| format!("gagal menjalankan '{command}': {e}");
    let result = match timeout_secs.filter(|secs| *secs > 0) {
        None => process.output().map_err(fail)?,
        Some(secs) => {
            let child = process
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(fail)?;
            let pid = child.id();
            let (send, receive) = std::sync::mpsc::channel();
            std::thread::spawn(move || send.send(child.wait_with_output()));
            match receive.recv_timeout(Duration::from_secs(secs)) {
                Ok(result) => result.map_err(fail)?,
                Err(_) => {
                    kill_tree(pid);
                    return Err(format!("'{command}' melewati batas waktu {secs} detik"));
                }
            }
        }
    };

    if !result.status.success() {
        return Err(format!(
            "'{command}' gagal ({}): {}",
            result.status,
            String::from_utf8_lossy(&result.stderr).trim_end()
        ));
    }
    Ok(String::from_utf8_lossy(&result.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_string())
}

fn kill_tree(pid: u32) {
    #[cfg(unix)]
    let result = Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .status();
    #[cfg(windows)]
    let result = {
        let mut kill = Command::new("taskkill");
        std::os::windows::process::CommandExt::creation_flags(&mut kill, 0x0800_0000);
        kill.args(["/T", "/F", "/PID", &pid.to_string()]).status()
    };
    if let Err(e) = result {
        eprintln!("gagal menghentikan proses {pid}: {e}");
    }
}

/// Output = isi file (harus teks UTF-8).
pub fn read_file(path: &str, prev: &str) -> Result<String, String> {
    let path = resolve(path, prev);
    std::fs::read_to_string(&path).map_err(|e| format!("gagal membaca {}: {e}", path.display()))
}

/// Menimpa file, membuat folder induk bila belum ada. Output = path file.
pub fn write_file(path: &str, content: &str, prev: &str) -> Result<String, String> {
    let path = resolve(path, prev);
    let fail = |e| format!("gagal menulis {}: {e}", path.display());
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    std::fs::write(&path, render(content, prev)).map_err(fail)?;
    Ok(path.display().to_string())
}

/// Output = path file (bukan folder) di `path`, urut abjad, satu per baris.
pub fn list_files(path: &str, pattern: Option<&str>, prev: &str) -> Result<String, String> {
    let dir = resolve(path, prev);
    let pattern = pattern
        .map(glob::Pattern::new)
        .transpose()
        .map_err(|e| format!("pola file tidak valid: {e}"))?;
    let fail = |e| format!("gagal membaca folder {}: {e}", dir.display());

    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let name = entry.file_name();
        let cocok = pattern
            .as_ref()
            .is_none_or(|p| p.matches(&name.to_string_lossy()));
        if cocok && entry.path().is_file() {
            files.push(entry.path().display().to_string());
        }
    }
    files.sort();
    Ok(files.join("\n"))
}
