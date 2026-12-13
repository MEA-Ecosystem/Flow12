//! Peringatan saat workflow gagal: notifikasi, alarm bersuara, dan perintah kustom.
//! Dikirim oleh daemon, jadi tetap jalan walau aplikasi ditutup atau tanpa layar.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    #[default]
    Notify,
    /// Notifikasi ditambah bunyi berulang sampai dimatikan.
    Alarm,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    /// Alarm berhenti sendiri setelah sekian menit.
    pub alarm_minutes: u64,
    /// Dijalankan lewat `sh -c` (Windows: PowerShell). Kosong = tidak ada.
    pub command: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Notify,
            alarm_minutes: 5,
            command: String::new(),
        }
    }
}

fn path(root: &Path) -> PathBuf {
    root.join("alerts.json")
}

/// File yang belum ada atau rusak dianggap pengaturan bawaan.
pub fn load(root: &Path) -> Settings {
    std::fs::read_to_string(path(root))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(root: &Path, settings: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    std::fs::write(path(root), serde_json::to_string_pretty(settings)?)
}

static RINGING: AtomicBool = AtomicBool::new(false);

pub fn ringing() -> bool {
    RINGING.load(Ordering::SeqCst)
}

pub fn silence() {
    RINGING.store(false, Ordering::SeqCst);
}

/// Mengirim peringatan sesuai pengaturan, tanpa menahan pemanggil.
pub fn fire(root: &Path, workflow: &str, error: &str) {
    let settings = load(root);
    let title = format!("Flow12: {workflow} gagal");
    let body: String = error.chars().take(200).collect();

    if !settings.command.trim().is_empty() {
        let mut command = script(&settings.command);
        command
            .env("FLOW12_WORKFLOW", workflow)
            .env("FLOW12_ERROR", &body);
        thread::spawn(move || run(command));
    }
    if settings.mode == Mode::Off {
        return;
    }
    let popup = notification(&title, &body);
    thread::spawn(move || run(popup));

    // Satu alarm saja walau banyak workflow gagal bersamaan.
    if settings.mode == Mode::Alarm && !RINGING.swap(true, Ordering::SeqCst) {
        let sound = root.join("alarm.wav");
        let limit = Duration::from_secs(settings.alarm_minutes.clamp(1, 60) * 60);
        thread::spawn(move || ring(&sound, limit));
    }
}

fn run(mut command: Command) {
    if let Err(e) = command.status() {
        eprintln!("gagal mengirim peringatan: {e}");
    }
}

fn quiet(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

/// Data hanya dikirim lewat environment, tidak disisipkan ke skrip.
fn script(text: &str) -> Command {
    let (program, flags): (&str, &[&str]) = if cfg!(windows) {
        ("powershell", &["-NoProfile", "-Command"])
    } else {
        ("sh", &["-c"])
    };
    let mut command = quiet(program);
    command.args(flags).arg(text);
    command
}

fn notification(title: &str, body: &str) -> Command {
    let mut command = if cfg!(windows) {
        script(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
             $n = New-Object System.Windows.Forms.NotifyIcon; \
             $n.Icon = [System.Drawing.SystemIcons]::Error; $n.Visible = $true; \
             $n.ShowBalloonTip(10000, $env:F12_TITLE, $env:F12_BODY, 'Error'); \
             Start-Sleep 10; $n.Dispose()",
        )
    } else if cfg!(target_os = "macos") {
        let mut command = quiet("osascript");
        command.args([
            "-e",
            "display notification (system attribute \"F12_BODY\") with title (system attribute \"F12_TITLE\")",
        ]);
        command
    } else {
        let mut command = quiet("notify-send");
        command.args(["-u", "critical", "--", title, body]);
        command
    };
    command.env("F12_TITLE", title).env("F12_BODY", body);
    command
}

fn ring(sound: &Path, limit: Duration) {
    if let Err(e) = std::fs::write(sound, wav()) {
        eprintln!("gagal menyiapkan suara alarm: {e}");
    }
    let started = Instant::now();
    while ringing() && started.elapsed() < limit {
        let Some(mut player) = play(sound) else {
            eprintln!("alarm: tidak ada pemutar suara (paplay/aplay)");
            break;
        };
        while matches!(player.try_wait(), Ok(None)) {
            if !ringing() {
                let _ = player.kill();
            }
            thread::sleep(Duration::from_millis(100));
        }
        let _ = player.wait();
        thread::sleep(Duration::from_millis(500));
    }
    silence();
}

fn play(sound: &Path) -> Option<std::process::Child> {
    if cfg!(windows) {
        let mut command = script("(New-Object Media.SoundPlayer $env:F12_SOUND).PlaySync()");
        return command.env("F12_SOUND", sound).spawn().ok();
    }
    let players: &[&str] = if cfg!(target_os = "macos") {
        &["afplay"]
    } else {
        &["paplay", "aplay"]
    };
    players.iter().find_map(|p| quiet(p).arg(sound).spawn().ok())
}

/// Tiga bip 880 Hz, PCM 16-bit mono 8 kHz.
fn wav() -> Vec<u8> {
    const RATE: u32 = 8000;
    let samples: Vec<i16> = (0..RATE * 12 / 10)
        .map(|i| {
            let on = i % (RATE * 4 / 10) < RATE / 4;
            let high = (i * 880 * 2 / RATE).is_multiple_of(2);
            match (on, high) {
                (false, _) => 0,
                (true, true) => 20_000,
                (true, false) => -20_000,
            }
        })
        .collect();
    let size = samples.len() as u32 * 2;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&[1, 0, 1, 0]);
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&[2, 0, 16, 0]);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pengaturan_tersimpan_dan_bawaan_notifikasi() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load(tmp.path()).mode, Mode::Notify);
        let settings = Settings {
            mode: Mode::Alarm,
            ..Settings::default()
        };
        save(tmp.path(), &settings).unwrap();
        assert_eq!(load(tmp.path()).mode, Mode::Alarm);
    }

    #[cfg(unix)]
    #[test]
    fn perintah_kustom_menerima_pesan_error() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("hasil");
        let settings = Settings {
            mode: Mode::Off,
            command: format!("echo \"$FLOW12_ERROR\" > '{}'", out.display()),
            ..Settings::default()
        };
        save(tmp.path(), &settings).unwrap();
        fire(tmp.path(), "Tes", "rusak $(false)");
        for _ in 0..50 {
            if std::fs::read_to_string(&out).is_ok_and(|t| t.trim() == "rusak $(false)") {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("perintah tidak jalan");
    }
}
