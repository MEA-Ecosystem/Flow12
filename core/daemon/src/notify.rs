//! Notifikasi desktop untuk node Notify. Teks dikirim lewat argumen/environment,
//! tidak pernah disisipkan ke skrip, jadi isinya tidak bisa jadi perintah.

use std::process::{Command, Stdio};

const MAX_TITLE: usize = 100;
const MAX_BODY: usize = 400;

fn quiet(program: &str) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

/// Notifikasi dengan tombol Setujui/Tolak (Linux). Proses yang dikembalikan selesai
/// setelah tombol ditekan atau notifikasi ditutup, dan mencetak `approve`/`reject`.
/// `None` = sistem ini tidak mendukungnya.
pub fn ask(title: &str, message: &str) -> Option<std::process::Child> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let body: String = message.chars().take(MAX_BODY).collect();
    quiet("notify-send")
        .args(["-a", "Flow12", "-u", "critical", "-A", "approve=Setujui", "-A", "reject=Tolak", "--", title, &body])
        .stdout(Stdio::piped())
        .spawn()
        .ok()
}

/// Mengirim notifikasi tanpa menunggu notifikasinya hilang.
/// Gagal hanya kalau programnya tidak bisa dijalankan.
pub fn send(title: &str, message: &str) -> Result<(), String> {
    let title: String = title.chars().take(MAX_TITLE).collect();
    let body: String = message.chars().take(MAX_BODY).collect();

    let mut command = if cfg!(windows) {
        let mut c = quiet("powershell");
        c.args([
            "-NoProfile",
            "-Command",
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
             $n = New-Object System.Windows.Forms.NotifyIcon; \
             $n.Icon = [System.Drawing.SystemIcons]::Information; $n.Visible = $true; \
             $n.ShowBalloonTip(8000, $env:F12_TITLE, $env:F12_BODY, 'Info'); \
             Start-Sleep 8; $n.Dispose()",
        ]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = quiet("osascript");
        c.args([
            "-e",
            "display notification (system attribute \"F12_BODY\") with title (system attribute \"F12_TITLE\")",
        ]);
        c
    } else {
        let mut c = quiet("notify-send");
        c.args(["--", &title, &body]);
        c
    };
    command.env("F12_TITLE", &title).env("F12_BODY", &body);

    let mut child = command
        .spawn()
        .map_err(|e| format!("gagal mengirim notifikasi: {e}"))?;
    // Menuai proses di thread lain supaya tidak jadi zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
