//! Node integrasi: kirim email (SMTP) dan unduh file.

use crate::executor::render;
use crate::model::{NodeKind, SmtpSecurity};
use crate::nodes::resolve;
use crate::variables::VariableStore;
use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};
use std::collections::HashMap;
use std::io::Read;
use std::time::Duration;

const SMTP_TIMEOUT: Duration = Duration::from_secs(60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_ATTACHMENT_BYTES: u64 = 20 * 1024 * 1024;

pub fn send_email(kind: &NodeKind, prev: &str, vars: &VariableStore) -> Result<String, String> {
    let NodeKind::Email { host, port, security, username, password_var, from, to, subject, body, attachments } = kind
    else {
        return Err("bukan node Email".to_string());
    };
    let password = vars
        .resolve(password_var)
        .map_err(|e| format!("variable '{password_var}': {e}"))?;

    // Semua teks yang meninggalkan komputer tidak boleh memuat isi secret.
    let safe = |template: &str| -> Result<String, String> {
        let text = render(template, prev, vars)?;
        if vars.redact(&text) != text {
            return Err("email mengandung isi variable rahasia; tidak dikirim".to_string());
        }
        Ok(text)
    };
    let mailbox = |address: &str| -> Result<Mailbox, String> {
        address.trim().parse().map_err(|_| format!("alamat email tidak valid: {}", address.trim()))
    };

    let host = safe(host)?;
    let username = safe(username)?;
    let from = safe(from)?;
    let from = if from.trim().is_empty() { username.clone() } else { from };

    let mut message = Message::builder().from(mailbox(&from)?).subject(safe(subject)?);
    let recipients = safe(to)?;
    let recipients: Vec<&str> = recipients.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if recipients.is_empty() {
        return Err("penerima kosong".to_string());
    }
    for address in recipients {
        message = message.to(mailbox(address)?);
    }

    let body = safe(body)?;
    let files = safe(attachments)?;
    let mut parts = MultiPart::mixed().singlepart(SinglePart::plain(body));
    let mut total = 0u64;
    for line in files.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let path = crate::nodes::expand(line.to_string());
        let fail = |e: std::io::Error| format!("lampiran {}: {e}", path.display());
        let meta = std::fs::metadata(&path).map_err(fail)?;
        if !meta.is_file() {
            return Err(format!("lampiran bukan file: {}", path.display()));
        }
        total += meta.len();
        if total > MAX_ATTACHMENT_BYTES {
            return Err("total lampiran melebihi 20 MB".to_string());
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let binary = ContentType::parse("application/octet-stream").map_err(|e| e.to_string())?;
        parts = parts.singlepart(Attachment::new(name).body(std::fs::read(&path).map_err(fail)?, binary));
    }
    let message = message.multipart(parts).map_err(|e| format!("email tidak bisa disusun: {e}"))?;

    let fail = |e: lettre::transport::smtp::Error| vars.redact(&format!("Email gagal: {e}"));
    let relay = match security {
        SmtpSecurity::Starttls => SmtpTransport::starttls_relay(host.trim()),
        SmtpSecurity::Tls => SmtpTransport::relay(host.trim()),
    }
    .map_err(fail)?;
    relay
        .port(*port)
        .credentials(Credentials::new(username, password))
        .timeout(Some(SMTP_TIMEOUT))
        .build()
        .send(&message)
        .map_err(fail)?;
    Ok(prev.to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn download(
    url: &str,
    path: &str,
    headers: &HashMap<String, String>,
    overwrite: bool,
    max_mb: u64,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    let url = render(url, prev, vars)?;
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("URL harus diawali http:// atau https://".to_string());
    }
    let dest = resolve(path, prev, vars)?;
    if dest.is_dir() || dest.file_name().is_none() || dest.to_string_lossy().ends_with(['/', '\\']) {
        return Err(format!("path harus berupa nama file, bukan folder: {}", dest.display()));
    }
    if dest.exists() && !overwrite {
        return Err(format!("file sudah ada: {} (aktifkan overwrite untuk menimpa)", dest.display()));
    }

    let fail = |e: String| vars.redact(&format!("Unduh gagal: {e}"));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .build()
        .into();
    let mut request = agent.get(url);
    for (name, value) in headers {
        request = request.header(name, render(value, prev, vars)?);
    }
    let response = request.call().map_err(|e| fail(e.to_string()))?;

    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| fail(e.to_string()))?;
    }
    // Ditulis ke file sementara dulu supaya unduhan putus tidak merusak tujuan.
    let mut part = dest.clone().into_os_string();
    part.push(format!(".{}.part", uuid::Uuid::new_v4()));
    let part = std::path::PathBuf::from(part);
    let limit = max_mb * 1024 * 1024;
    let save = || -> Result<(), String> {
        let mut reader = response.into_body().into_reader().take(limit + 1);
        let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let written = std::io::copy(&mut reader, &mut file).map_err(|e| e.to_string())?;
        if written > limit {
            return Err(format!("ukuran file melebihi {max_mb} MB"));
        }
        drop(file);
        std::fs::rename(&part, &dest).map_err(|e| e.to_string())
    };
    if let Err(e) = save() {
        let _ = std::fs::remove_file(&part);
        return Err(fail(e));
    }
    Ok(dest.display().to_string())
}
