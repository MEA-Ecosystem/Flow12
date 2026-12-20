//! IPC lokal antara UI dan daemon: satu baris JSON per permintaan/balasan,
//! lewat Unix socket (Linux/macOS) atau named pipe (Windows).

use crate::auth::Profile;
use crate::executor::Execution;
use crate::live_log::LiveEvent;
use crate::term::{Origin, TermInfo};
use crate::term_ai::{Approval, Decision, Kind, Mode};
use interprocess::local_socket::{prelude::*, ListenerOptions, Name, Stream};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
pub enum Request {
    Ping,
    Run { id: Uuid },
    Stop,
    /// Apakah alarm sedang berbunyi.
    Alarm,
    Silence,
    TestAlert,
    /// Seperti `Run`, tapi kegagalan memicu peringatan (dipakai tray).
    RunAlert { id: Uuid },
    /// Dikirim UI setelah menangkap `flow12://auth/callback?code=...`
    /// lewat deep link. `code` ditukar daemon menjadi token asli lewat
    /// Edge Function `flow12-auth-exchange` (lihat modul `auth`).
    AuthCallback { code: String },
    /// Apakah sudah login akun MEA Ecosystem.
    AuthStatus,
    /// Hapus sesi tersimpan (logout).
    AuthLogout,
    /// Log real-time: peristiwa eksekusi dengan nomor urut di atas `since`
    /// (0 untuk semuanya). Lihat modul `live_log`.
    Events { since: u64 },
    /// Minta semua eksekusi yang sedang berjalan dari satu workflow berhenti
    /// (setelah node yang sedang berjalan selesai).
    StopWorkflow { id: Uuid },
    /// Terminal: buat sesi baru (shell di dalam PTY). Lihat modul `term`.
    TermCreate {
        cwd: Option<String>,
        shell: Option<String>,
        cols: u16,
        rows: u16,
        #[serde(default)]
        origin: Origin,
    },
    /// Terminal: kirim input (ketikan/teks tempel) ke sesi.
    TermWrite { id: String, data: String },
    /// Terminal: baca output sejak `since`; menunggu sampai `wait_ms`
    /// kalau belum ada yang baru.
    TermRead { id: String, since: u64, wait_ms: u64 },
    TermResize { id: String, cols: u16, rows: u16 },
    /// Terminal: hentikan proses sesi dan buang sesinya.
    TermKill { id: String },
    TermList,
    /// Terminal untuk AI: mode akses saat ini.
    TermAiMode,
    /// Terminal untuk AI: ubah mode (hanya dari aplikasi, tidak lewat MCP).
    TermAiSetMode { mode: Mode },
    /// Terminal untuk AI: minta persetujuan user dan tunggu jawabannya.
    TermAsk {
        kind: Kind,
        session: String,
        text: String,
        wait_ms: u64,
    },
    /// Terminal untuk AI: permintaan yang menunggu jawaban user.
    TermApprovals,
    /// Terminal untuk AI: jawaban user untuk satu permintaan.
    TermDecide { id: String, allow: bool },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Response {
    Ok,
    Alarm { ringing: bool },
    Run { execution: Execution },
    /// Balasan untuk `StopWorkflow`: jumlah eksekusi yang diminta berhenti.
    Stopped { count: usize },
    /// Balasan untuk `Events`. Kirim `next` sebagai `since` berikutnya;
    /// kalau `epoch` berubah, daemon restart dan UI harus mulai dari awal.
    Events {
        epoch: u64,
        next: u64,
        events: Vec<LiveEvent>,
    },
    Error { message: String },
    /// Balasan untuk `TermCreate`.
    TermCreated { session: TermInfo },
    /// Balasan untuk `TermRead`. `data` berisi byte mentah dalam base64;
    /// kirim `next` sebagai `since` berikutnya.
    TermOutput {
        next: u64,
        data: String,
        truncated: bool,
        exited: Option<i32>,
    },
    /// Balasan untuk `TermList`.
    TermList { sessions: Vec<TermInfo> },
    /// Balasan untuk `TermAiMode`.
    TermAiMode { mode: Mode },
    /// Balasan untuk `TermAsk`.
    TermDecision { decision: Decision },
    /// Balasan untuk `TermApprovals`.
    TermApprovals { items: Vec<Approval> },
    /// Balasan untuk `AuthStatus`. `profile` berisi data tampilan
    /// (nama/avatar) kalau sudah pernah berhasil diambil sebelumnya --
    /// `None` berarti UI pakai fallback inisial, baik karena belum
    /// login maupun karena profil belum/gagal diambil.
    AuthStatus {
        logged_in: bool,
        profile: Option<Profile>,
    },
}

/// Daemon yang lebih lama menjawab permintaan yang belum dikenalnya dengan
/// error penguraian ("unknown variant ..."). UI memakainya untuk mengenali
/// daemon yang perlu dimulai ulang setelah aplikasi diperbarui.
pub fn is_unknown_request(message: &str) -> bool {
    message.contains("unknown variant")
}

#[cfg(unix)]
fn socket_name(root: &Path) -> io::Result<Name<'static>> {
    use interprocess::local_socket::GenericFilePath;
    root.join("flow12d.sock").to_fs_name::<GenericFilePath>()
}

/// Nama pipe dibedakan per folder data, jadi per user.
#[cfg(windows)]
fn socket_name(root: &Path) -> io::Result<Name<'static>> {
    use interprocess::local_socket::GenericNamespaced;
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    root.hash(&mut hasher);
    format!("flow12d-{:x}", hasher.finish()).to_ns_name::<GenericNamespaced>()
}

/// Mengirim satu permintaan ke daemon dan menunggu balasannya.
pub fn send(root: &Path, request: &Request) -> io::Result<Response> {
    let mut stream = Stream::connect(socket_name(root)?)?;
    write_line(&mut stream, request)?;
    read_line(&stream)
}

/// Membuka socket dan melayani permintaan di thread terpisah. Gagal dengan
/// `AddrInUse` kalau daemon lain sudah memakai folder data yang sama.
pub fn serve<F>(root: &Path, handle: F) -> io::Result<()>
where
    F: Fn(Request) -> Response + Clone + Send + 'static,
{
    std::fs::create_dir_all(root)?;
    if send(root, &Request::Ping).is_ok() {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    // Sisa daemon yang mati paksa: tidak ada yang menjawab, aman dihapus.
    #[cfg(unix)]
    let _ = std::fs::remove_file(root.join("flow12d.sock"));

    let listener = ListenerOptions::new()
        .name(socket_name(root)?)
        .create_sync()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let only_owner = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(root.join("flow12d.sock"), only_owner)?;
    }

    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let handle = handle.clone();
            std::thread::spawn(move || {
                let response = match read_line(&stream) {
                    Ok(request) => handle(request),
                    Err(e) => Response::Error {
                        message: e.to_string(),
                    },
                };
                let _ = write_line(&mut stream, &response);
            });
        }
    });
    Ok(())
}

fn write_line(stream: &mut Stream, value: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.flush()
}

fn read_line<T: for<'de> Deserialize<'de>>(stream: &Stream) -> io::Result<T> {
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Menjawab persis seperti daemon lama terhadap perintah yang belum ia
    /// kenal: server asli menolak baris yang tidak bisa diurai sebagai `Request`.
    #[test]
    fn perintah_asing_dikenali_sebagai_daemon_lama() {
        let tmp = tempfile::tempdir().unwrap();
        serve(tmp.path(), |_| Response::Ok).unwrap();

        let mut stream = Stream::connect(socket_name(tmp.path()).unwrap()).unwrap();
        stream.write_all(b"{\"cmd\":\"perintah_masa_depan\"}\n").unwrap();
        stream.flush().unwrap();
        match read_line::<Response>(&stream).unwrap() {
            Response::Error { message } => assert!(is_unknown_request(&message), "{message}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn error_lain_bukan_daemon_lama() {
        assert!(!is_unknown_request("workflow tidak ditemukan"));
        assert!(!is_unknown_request("gagal membuka IPC"));
    }
}
