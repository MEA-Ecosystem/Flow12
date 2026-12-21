//! Clipboard sistem lewat program bawaan OS (tanpa library tambahan, jadi
//! daemon tetap bisa jalan tanpa lingkungan desktop). Teks selalu lewat
//! stdin/stdout, tidak pernah disisipkan ke perintah.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

const MAX_BYTES: usize = 1_000_000;

#[cfg(windows)]
fn hidden(command: &mut Command) {
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
}
#[cfg(not(windows))]
fn hidden(_: &mut Command) {}

/// Pasangan (program, argumen) yang dicoba berurutan sampai ada yang terpasang.
fn candidates(write: bool) -> Vec<(&'static str, Vec<&'static str>)> {
    if cfg!(windows) {
        let script = if write {
            "[Console]::InputEncoding=[Text.Encoding]::UTF8; Set-Clipboard -Value ([Console]::In.ReadToEnd())"
        } else {
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Clipboard -Raw"
        };
        vec![("powershell", vec!["-NoProfile", "-Command", script])]
    } else if cfg!(target_os = "macos") {
        vec![(if write { "pbcopy" } else { "pbpaste" }, vec![])]
    } else if write {
        vec![
            ("wl-copy", vec![]),
            ("xclip", vec!["-selection", "clipboard", "-i"]),
            ("xsel", vec!["--clipboard", "--input"]),
        ]
    } else {
        vec![
            ("wl-paste", vec!["--no-newline"]),
            ("xclip", vec!["-selection", "clipboard", "-o"]),
            ("xsel", vec!["--clipboard", "--output"]),
        ]
    }
}

fn spawn(write: bool) -> Result<std::process::Child, String> {
    let mut missing = Vec::new();
    for (program, args) in candidates(write) {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(if write { Stdio::piped() } else { Stdio::null() })
            .stdout(if write { Stdio::null() } else { Stdio::piped() })
            .stderr(Stdio::null());
        hidden(&mut command);
        match command.spawn() {
            Ok(child) => return Ok(child),
            Err(_) => missing.push(program),
        }
    }
    Err(format!("clipboard tidak tersedia; pasang salah satu: {}", missing.join(", ")))
}

pub fn read() -> Result<String, String> {
    let mut child = spawn(false)?;
    let mut bytes = Vec::new();
    if let Some(out) = child.stdout.take() {
        out.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("gagal membaca clipboard: {e}"))?;
    }
    let _ = child.wait();
    if bytes.len() > MAX_BYTES {
        return Err("isi clipboard terlalu besar (maks. 1 MB)".to_string());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn write(text: &str) -> Result<(), String> {
    if text.len() > MAX_BYTES {
        return Err("teks terlalu besar untuk clipboard (maks. 1 MB)".to_string());
    }
    let mut child = spawn(true)?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes()).map_err(|e| format!("gagal menulis clipboard: {e}"))?;
    }
    let status = child.wait().map_err(|e| format!("gagal menulis clipboard: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("program clipboard gagal (apakah ada sesi desktop?)".to_string())
    }
}
