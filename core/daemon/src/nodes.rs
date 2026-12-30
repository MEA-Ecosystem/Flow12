//! Implementasi node action: Shell Command serta Baca, Tulis, dan List File.

use crate::executor::render;
use crate::variables::VariableStore;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Mengisi `{{prev.output}}`/`{{var.NAMA}}` lalu membuka awalan `~` ke
/// folder home.
pub(crate) fn resolve(template: &str, prev: &str, vars: &VariableStore) -> Result<PathBuf, String> {
    render(template, prev, vars).map(expand)
}

/// Mengembangkan `~` di path yang sudah di-render.
pub(crate) fn expand(path: String) -> PathBuf {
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
    vars: &VariableStore,
) -> Result<String, String> {
    let rendered_args = args
        .iter()
        .map(|arg| render(arg, prev, vars))
        .collect::<Result<Vec<_>, _>>()?;

    let mut process = Command::new(command);
    process.args(rendered_args).stdin(Stdio::null());
    // Tanpa ini, tiap program memunculkan jendela konsol saat daemon
    // dijalankan oleh aplikasi desktop.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut process, 0x0800_0000);
    if let Some(dir) = working_dir {
        process.current_dir(resolve(dir, prev, vars)?);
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
pub fn read_file(path: &str, prev: &str, vars: &VariableStore) -> Result<String, String> {
    let path = resolve(path, prev, vars)?;
    std::fs::read_to_string(&path).map_err(|e| format!("gagal membaca {}: {e}", path.display()))
}

/// Menimpa file, membuat folder induk bila belum ada. Output = path file.
pub fn write_file(
    path: &str,
    content: &str,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    let path = resolve(path, prev, vars)?;
    let rendered_content = render(content, prev, vars)?;
    let fail = |e| format!("gagal menulis {}: {e}", path.display());
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    std::fs::write(&path, rendered_content).map_err(fail)?;
    Ok(path.display().to_string())
}

/// Menambahkan teks ke akhir file, membuat file & folder induk bila belum ada.
/// Output = path file.
pub fn append_file(
    path: &str,
    content: &str,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    use std::io::Write;
    let path = resolve(path, prev, vars)?;
    let rendered_content = render(content, prev, vars)?;
    let fail = |e| format!("gagal menambah isi {}: {e}", path.display());
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(fail)?;
    file.write_all(rendered_content.as_bytes()).map_err(fail)?;
    Ok(path.display().to_string())
}

/// Memindahkan/me-rename file atau folder dari `from` ke `to`.
/// Membuat folder induk tujuan bila belum ada. Output = path tujuan.
pub fn move_path(from: &str, to: &str, prev: &str, vars: &VariableStore) -> Result<String, String> {
    let from = resolve(from, prev, vars)?;
    let to = resolve(to, prev, vars)?;
    let fail = |e| format!("gagal memindahkan {} ke {}: {e}", from.display(), to.display());
    if let Some(parent) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    std::fs::rename(&from, &to).map_err(fail)?;
    Ok(to.display().to_string())
}

/// Menyalin file atau folder (rekursif) dari `from` ke `to`.
/// Membuat folder induk tujuan bila belum ada. Output = path tujuan.
pub fn copy_path(from: &str, to: &str, prev: &str, vars: &VariableStore) -> Result<String, String> {
    let from = resolve(from, prev, vars)?;
    let to = resolve(to, prev, vars)?;
    let fail = |e: std::io::Error| format!("gagal menyalin {} ke {}: {e}", from.display(), to.display());
    if let Some(parent) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    if from.is_dir() {
        copy_dir_recursive(&from, &to).map_err(fail)?;
    } else {
        std::fs::copy(&from, &to).map_err(fail)?;
    }
    Ok(to.display().to_string())
}

fn copy_dir_recursive(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &dest)?;
        } else {
            std::fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

/// Menghapus file atau folder (rekursif). Output = path yang dihapus.
pub fn delete_path(
    path: &str,
    recursive: bool,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    let path = resolve(path, prev, vars)?;
    let fail = |e| format!("gagal menghapus {}: {e}", path.display());
    if path.is_dir() {
        if recursive {
            std::fs::remove_dir_all(&path).map_err(fail)?;
        } else {
            std::fs::remove_dir(&path).map_err(fail)?;
        }
    } else {
        std::fs::remove_file(&path).map_err(fail)?;
    }
    Ok(path.display().to_string())
}

/// Output = path file (bukan folder) di `path`, urut abjad, satu per baris.
pub fn list_files(
    path: &str,
    pattern: Option<&str>,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    list_dir(resolve(path, prev, vars)?, pattern)
}

/// Isi folder yang path-nya sudah jadi.
pub(crate) fn list_dir(dir: PathBuf, pattern: Option<&str>) -> Result<String, String> {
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

/// Notifikasi desktop. Data masuk diteruskan apa adanya.
pub fn notify(title: &str, message: &str, prev: &str, vars: &VariableStore) -> Result<String, String> {
    let title = render(title, prev, vars)?;
    let message = render(message, prev, vars)?;
    crate::notify::send(&title, &message)?;
    Ok(prev.to_string())
}

/// Serempak ForEach/Parallel menulis `variables.json`; tanpa kunci ini
/// tulisan bisa saling menimpa.
static SET_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
const MAX_VALUE_CHARS: usize = 100_000;

/// Menulis variable plaintext. Menolak variable rahasia (tidak bisa ditimpa)
/// dan nilai yang mengandung isi rahasia (supaya rahasia tidak bocor jadi
/// plaintext lewat `{{var.RAHASIA}}` atau output node sebelumnya).
/// Data masuk diteruskan apa adanya.
pub fn set_variable(name: &str, value: &str, prev: &str, vars: &VariableStore) -> Result<String, String> {
    let value = render(value, prev, vars)?;
    if value.chars().count() > MAX_VALUE_CHARS {
        return Err(format!("nilai terlalu panjang (maks. {MAX_VALUE_CHARS} karakter)"));
    }
    if vars.redact(&value) != value {
        return Err("nilai mengandung isi variable rahasia; tidak boleh disimpan sebagai plaintext".to_string());
    }
    let _guard = SET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let existing = vars.list().map_err(|e| e.to_string())?;
    if existing.iter().any(|v| v.name == name && v.is_secret) {
        return Err(format!("variable '{name}' bersifat rahasia dan tidak bisa ditimpa oleh workflow"));
    }
    vars.set(name, false, &value).map_err(|e| e.to_string())?;
    Ok(prev.to_string())
}

/// Regex di atas data masuk (atau `input`). Mesin `regex` berjalan dalam
/// waktu linear, jadi pola buatan AI/pengguna tidak bisa membuat daemon macet.
pub fn regex_node(
    mode: crate::model::RegexMode,
    pattern: &str,
    replacement: &str,
    group: u8,
    input: Option<&str>,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    regex_with(mode, pattern, replacement, group, input, prev, &|t| render(t, prev, vars))
}

pub(crate) fn regex_with(
    mode: crate::model::RegexMode,
    pattern: &str,
    replacement: &str,
    group: u8,
    input: Option<&str>,
    prev: &str,
    fill: &dyn Fn(&str) -> Result<String, String>,
) -> Result<String, String> {
    use crate::model::RegexMode;
    const MAX_MATCHES: usize = 10_000;
    let text = match input.filter(|t| !t.is_empty()) {
        Some(template) => fill(template)?,
        None => prev.to_string(),
    };
    let re = regex::RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| format!("pola regex tidak valid: {e}"))?;
    let group = usize::from(group);
    if matches!(mode, RegexMode::Find | RegexMode::All) && group >= re.captures_len() {
        return Err(format!("grup {group} tidak ada di pola (ada {})", re.captures_len() - 1));
    }
    match mode {
        RegexMode::Test => Ok(re.is_match(&text).to_string()),
        RegexMode::Find => Ok(re
            .captures(&text)
            .and_then(|c| c.get(group))
            .map(|m| m.as_str().to_string())
            .unwrap_or_default()),
        RegexMode::All => {
            let found: Vec<&str> = re
                .captures_iter(&text)
                .filter_map(|c| c.get(group).map(|m| m.as_str()))
                .take(MAX_MATCHES)
                .collect();
            serde_json::to_string(&found).map_err(|e| e.to_string())
        }
        RegexMode::Replace => Ok(re.replace_all(&text, replacement).into_owned()),
    }
}

/// Zip atau ekstrak. Output = path hasil.
pub fn archive(
    mode: crate::model::ArchiveMode,
    source: &str,
    dest: &str,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    let source = resolve(source, prev, vars)?;
    let dest = resolve(dest, prev, vars)?;
    match mode {
        crate::model::ArchiveMode::Zip => crate::archive::zip_path(&source, &dest),
        crate::model::ArchiveMode::Unzip => crate::archive::unzip_to(&source, &dest),
    }
}

/// Baca atau tulis clipboard. Menulis ditolak kalau teks mengandung isi
/// variable rahasia. Mode write meneruskan data masuk apa adanya.
pub fn clipboard(
    mode: crate::model::ClipboardMode,
    text: &str,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    match mode {
        crate::model::ClipboardMode::Read => crate::clipboard::read(),
        crate::model::ClipboardMode::Write => {
            let text = render(text, prev, vars)?;
            if vars.redact(&text) != text {
                return Err("teks mengandung isi variable rahasia; tidak boleh ditulis ke clipboard".to_string());
            }
            crate::clipboard::write(&text)?;
            Ok(prev.to_string())
        }
    }
}

/// Telegram bot `sendMessage`. Token dibaca dari variable di sisi daemon;
/// URL (yang memuat token) tidak pernah dicatat, dan error disensor.
pub fn telegram(token_var: &str, chat_id: &str, text: &str, prev: &str, vars: &VariableStore) -> Result<String, String> {
    const MAX_CHARS: usize = 4096;
    let token = vars.resolve(token_var).map_err(|e| format!("variable '{token_var}': {e}"))?;
    let token = token.trim();
    // Bentuk bot token: `123456:ABC-def`. Membatasi karakter mencegah token
    // palsu menyisipkan `/`, `?`, atau `@` ke URL.
    if token.is_empty()
        || !token.contains(':')
        || !token.chars().all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '_' || c == '-')
    {
        return Err(format!("isi variable '{token_var}' bukan bot token Telegram yang valid"));
    }
    let chat_id = render(chat_id, prev, vars)?;
    let chat_id = chat_id.trim();
    if chat_id.is_empty() {
        return Err("chat_id kosong".to_string());
    }
    let text = render(text, prev, vars)?;
    if vars.redact(&text) != text {
        return Err("pesan mengandung isi variable rahasia; tidak dikirim".to_string());
    }
    if text.trim().is_empty() {
        return Err("pesan kosong".to_string());
    }
    let text: String = text.chars().take(MAX_CHARS).collect();
    let body = serde_json::json!({ "chat_id": chat_id, "text": text }).to_string();
    let url = format!("https://api.telegram.org/bot{token}/sendMessage");
    crate::http::post_json("Telegram", &url, &body).map_err(|e| vars.redact(&e))?;
    Ok(prev.to_string())
}

const DISCORD_PREFIXES: [&str; 4] = [
    "https://discord.com/api/webhooks/",
    "https://discordapp.com/api/webhooks/",
    "https://ptb.discord.com/api/webhooks/",
    "https://canary.discord.com/api/webhooks/",
];

/// Webhook Discord. Hanya alamat resmi Discord yang diterima, jadi variable
/// yang salah isi tidak bisa mengarahkan pesan ke server lain. Mention massal
/// (@everyone, @here, peran) dimatikan karena isi pesan bisa berasal dari luar.
pub fn discord(webhook_var: &str, content: &str, prev: &str, vars: &VariableStore) -> Result<String, String> {
    const MAX_CHARS: usize = 2000;
    let url = vars.resolve(webhook_var).map_err(|e| format!("variable '{webhook_var}': {e}"))?;
    let url = url.trim();
    let valid_chars = url.chars().all(|c| c.is_ascii_alphanumeric() || "/:._-?=&".contains(c));
    if !valid_chars || !DISCORD_PREFIXES.iter().any(|p| url.starts_with(p)) {
        return Err(format!("isi variable '{webhook_var}' bukan URL webhook Discord yang valid"));
    }
    let content = render(content, prev, vars)?;
    if vars.redact(&content) != content {
        return Err("pesan mengandung isi variable rahasia; tidak dikirim".to_string());
    }
    if content.trim().is_empty() {
        return Err("pesan kosong".to_string());
    }
    let content: String = content.chars().take(MAX_CHARS).collect();
    let body = serde_json::json!({ "content": content, "allowed_mentions": { "parse": [] } }).to_string();
    crate::http::post_json("Discord", url, &body).map_err(|e| vars.redact(&e))?;
    Ok(prev.to_string())
}
