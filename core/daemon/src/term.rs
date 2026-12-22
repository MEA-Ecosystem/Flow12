//! Terminal terintegrasi: sesi PTY yang hidup di daemon.
//!
//! Satu sesi = satu shell sungguhan di dalam pseudo-terminal, jadi program
//! interaktif (`vim`, `htop`, prompt yang minta input) dan warna berjalan
//! seperti di terminal biasa. UI (xterm.js) hanyalah salah satu klien; klien
//! lain (nanti: server MCP) memakai fungsi yang sama dari modul ini.
//!
//! Output ditampung di ring buffer per sesi dengan nomor urut byte yang naik
//! terus, mirip `live_log`. Klien membaca lewat [`read`] dengan `since`
//! (nomor urut terakhir yang sudah diterima). Pembacaan bersifat long-poll:
//! kalau belum ada output baru, [`read`] menunggu sampai ada atau waktu habis,
//! jadi latensi ketikan tetap rendah tanpa perlu koneksi streaming di IPC.
//!
//! Sesi hilang kalau daemon berhenti. Menutup jendela UI tidak mematikan sesi:
//! UI cukup memasang diri lagi dengan `since = 0` dan buffer diputar ulang.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chrono::{DateTime, Utc};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Output terakhir yang disimpan per sesi (byte). Yang lebih lama dibuang.
const BUFFER_BYTES: usize = 256 * 1024;
/// Batas sesi yang hidup bersamaan.
const MAX_SESSIONS: usize = 16;
/// Batas satu kali tulis (byte), mis. tempel teks besar.
const MAX_WRITE: usize = 1 << 20;
/// Batas satu balasan [`read`] (byte, sebelum base64).
const MAX_READ: usize = 256 * 1024;
/// Batas menunggu satu [`read`].
const MAX_WAIT_MS: u64 = 5_000;
/// Sesi yang sudah berakhir dibuang otomatis setelah selama ini.
const EXITED_TTL: Duration = Duration::from_secs(30 * 60);

/// Siapa yang membuat sesi. UI membedakan sesi `mcp` dari sesi milik user.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    #[default]
    User,
    Mcp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TermInfo {
    pub id: String,
    /// Nama shell tanpa path, untuk judul tab (mis. `bash`).
    pub title: String,
    pub shell: String,
    pub cwd: String,
    pub origin: Origin,
    pub created: DateTime<Utc>,
    pub running: bool,
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct CreateOptions {
    pub cwd: Option<String>,
    pub shell: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub origin: Origin,
}

/// Hasil satu [`read`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chunk {
    /// Kirim sebagai `since` pada pembacaan berikutnya.
    pub next: u64,
    /// Output mentah (byte terminal, termasuk escape sequence) dalam base64.
    pub data: String,
    /// `true` kalau output yang diminta sudah terbuang dari buffer.
    pub truncated: bool,
    /// Kode keluar, hanya diisi setelah SEMUA output terbaca.
    pub exited: Option<i32>,
}

#[derive(Default)]
struct State {
    buf: Vec<u8>,
    /// Nomor urut byte pertama di `buf`.
    base: u64,
    exit: Option<i32>,
    exited_at: Option<Instant>,
    reader_done: bool,
}

impl State {
    fn end(&self) -> u64 {
        self.base + self.buf.len() as u64
    }

    fn push(&mut self, bytes: &[u8], cap: usize) {
        self.buf.extend_from_slice(bytes);
        if self.buf.len() > cap {
            let cut = self.buf.len() - cap;
            self.buf.drain(..cut);
            self.base += cut as u64;
        }
    }

    /// Potongan output mulai `since` (paling banyak `max` byte).
    /// Mengembalikan awal sebenarnya, isi, dan apakah ada bagian yang terbuang.
    fn slice_from(&self, since: u64, max: usize) -> (u64, &[u8], bool) {
        let truncated = since < self.base;
        let start = since.clamp(self.base, self.end());
        let from = (start - self.base) as usize;
        let to = (from + max).min(self.buf.len());
        (start, &self.buf[from..to], truncated)
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

struct Session {
    info: TermInfo,
    shared: Arc<Shared>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

type Sessions = Mutex<HashMap<String, Arc<Session>>>;

fn sessions() -> &'static Sessions {
    static SESSIONS: OnceLock<Sessions> = OnceLock::new();
    SESSIONS.get_or_init(Default::default)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn find(id: &str) -> Result<Arc<Session>, String> {
    lock(sessions())
        .get(id)
        .cloned()
        .ok_or_else(|| "sesi terminal tidak ditemukan".to_string())
}

fn home_dir() -> PathBuf {
    directories::BaseDirs::new().map_or_else(|| PathBuf::from("."), |d| d.home_dir().to_path_buf())
}

/// Shell bawaan: `$SHELL` di Linux/macOS, PowerShell di Windows.
fn default_shell() -> String {
    #[cfg(windows)]
    {
        let on_path = std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|dir| dir.join("pwsh.exe").is_file())
        });
        if on_path { "pwsh.exe" } else { "powershell.exe" }.to_string()
    }
    #[cfg(not(windows))]
    {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty() && Path::new(s).is_file())
            .unwrap_or_else(|| "/bin/sh".to_string())
    }
}

/// Persiapan PowerShell milik AI. PSReadLine dilepas karena merusak ketikan yang
/// masuk beruntun; terminal milik user tidak disentuh.
const AI_POWERSHELL_INIT: &str = "Remove-Module PSReadLine -ErrorAction SilentlyContinue; \
$ProgressPreference = 'SilentlyContinue'; \
if ($PSStyle) { $PSStyle.OutputRendering = 'PlainText' }; \
[Console]::OutputEncoding = $OutputEncoding = New-Object Text.UTF8Encoding $false";

pub(crate) fn is_powershell(shell: &str) -> bool {
    let stem = shell_title(shell).to_ascii_lowercase();
    matches!(stem.as_str(), "pwsh" | "powershell")
}

fn shell_title(shell: &str) -> String {
    Path::new(shell)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("shell")
        .to_string()
}

fn pty_size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.clamp(1, 500),
        cols: cols.clamp(1, 500),
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Membuang sesi yang sudah lama berakhir supaya tidak menumpuk kalau UI
/// lupa menutupnya (mis. aplikasi mati paksa).
fn purge_exited() {
    lock(sessions()).retain(|_, s| {
        let st = lock(&s.shared.state);
        st.exited_at.is_none_or(|t| t.elapsed() <= EXITED_TTL)
    });
}

/// Membuat sesi baru dan langsung menjalankan shell di dalamnya.
pub fn create(opts: CreateOptions) -> Result<TermInfo, String> {
    purge_exited();
    if lock(sessions()).len() >= MAX_SESSIONS {
        return Err(format!("terlalu banyak terminal terbuka (maksimal {MAX_SESSIONS})"));
    }

    let shell = opts
        .shell
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(default_shell);
    let cwd = opts
        .cwd
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(home_dir);

    let pair = native_pty_system()
        .openpty(pty_size(opts.cols, opts.rows))
        .map_err(|e| format!("gagal membuka terminal: {e}"))?;

    let mut cmd = CommandBuilder::new(&shell);
    #[cfg(target_os = "macos")]
    cmd.arg("-l");
    let powershell = is_powershell(&shell);
    if powershell || cfg!(windows) {
        cmd.arg("-NoLogo");
    }
    if powershell && opts.origin == Origin::Mcp {
        cmd.args(["-NoProfile", "-NoExit", "-Command", AI_POWERSHELL_INIT]);
    }
    cmd.cwd(&cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("TERM_PROGRAM", "Flow12");

    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("gagal menjalankan {shell}: {e}"))?;
    // Ujung slave hanya perlu hidup di proses anak.
    drop(pair.slave);

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("gagal membaca terminal: {e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("gagal menulis ke terminal: {e}"))?;
    let writer = Arc::new(Mutex::new(writer));
    // PowerShell menanyakan posisi kursor (ESC[6n) dan salah membaca ketikan kalau
    // tidak dijawab, padahal jendela Flow12 bisa sedang tertutup. Untuk PowerShell
    // milik AI, daemon yang menjawab (UI sengaja tidak, lihat Terminal.jsx).
    let responder = (powershell && opts.origin == Origin::Mcp).then(|| writer.clone());
    let killer = child.clone_killer();

    let info = TermInfo {
        id: Uuid::new_v4().simple().to_string()[..8].to_string(),
        title: shell_title(&shell),
        shell,
        cwd: cwd.display().to_string(),
        origin: opts.origin,
        created: Utc::now(),
        running: true,
        exit_code: None,
    };
    let shared = Arc::new(Shared::default());

    let sh = shared.clone();
    std::thread::Builder::new()
        .name("term-reader".into())
        .spawn(move || {
            let mut chunk = [0u8; 8192];
            // Sisa potongan sebelumnya, untuk permintaan yang terbelah dua.
            let mut tail: Vec<u8> = Vec::new();
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        lock(&sh.state).push(&chunk[..n], BUFFER_BYTES);
                        sh.cv.notify_all();
                        if let Some(writer) = &responder {
                            tail.extend_from_slice(&chunk[..n]);
                            let asked = tail.windows(4).filter(|w| w == b"\x1b[6n").count();
                            if asked > 0 {
                                let mut w = lock(writer);
                                let _ = w.write_all(&b"\x1b[1;1R".repeat(asked));
                                let _ = w.flush();
                            }
                            tail.drain(..tail.len().saturating_sub(3));
                        }
                    }
                }
            }
            lock(&sh.state).reader_done = true;
            sh.cv.notify_all();
        })
        .map_err(|e| e.to_string())?;

    let sh = shared.clone();
    std::thread::Builder::new()
        .name("term-waiter".into())
        .spawn(move || {
            let code = child.wait().map_or(-1, |s| s.exit_code() as i32);
            // Beri pembaca waktu menguras sisa output sebelum sesi dinyatakan
            // selesai. Di Windows pembaca kadang tidak pernah menerima EOF.
            let deadline = Instant::now() + Duration::from_millis(300);
            let mut st = lock(&sh.state);
            while !st.reader_done {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                st = sh
                    .cv
                    .wait_timeout(st, deadline - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            st.exit = Some(code);
            st.exited_at = Some(Instant::now());
            drop(st);
            sh.cv.notify_all();
        })
        .map_err(|e| e.to_string())?;

    let session = Arc::new(Session {
        info: info.clone(),
        shared,
        writer,
        master: Mutex::new(pair.master),
        killer: Mutex::new(killer),
    });
    lock(sessions()).insert(info.id.clone(), session);
    Ok(info)
}

fn info_of(s: &Session) -> TermInfo {
    let exit = lock(&s.shared.state).exit;
    TermInfo {
        running: exit.is_none(),
        exit_code: exit,
        ..s.info.clone()
    }
}

/// Semua sesi, yang paling lama dibuat lebih dulu.
pub fn list() -> Vec<TermInfo> {
    let mut all: Vec<TermInfo> = lock(sessions()).values().map(|s| info_of(s)).collect();
    all.sort_by_key(|i| i.created);
    all
}

/// Mengirim input (ketikan atau teks tempel) ke shell.
pub fn write(id: &str, data: &str) -> Result<(), String> {
    if data.len() > MAX_WRITE {
        return Err("input terlalu besar".into());
    }
    let s = find(id)?;
    if lock(&s.shared.state).exit.is_some() {
        return Err("proses di terminal ini sudah selesai".into());
    }
    let mut w = lock(&s.writer);
    let result = w.write_all(data.as_bytes()).and_then(|()| w.flush());
    result.map_err(|e| format!("gagal menulis ke terminal: {e}"))
}

/// Mengubah ukuran terminal (kolom x baris).
pub fn resize(id: &str, cols: u16, rows: u16) -> Result<(), String> {
    let s = find(id)?;
    let result = lock(&s.master).resize(pty_size(cols, rows));
    result.map_err(|e| format!("gagal mengubah ukuran terminal: {e}"))
}

/// Membaca output mulai `since`. Menunggu paling lama `wait_ms` kalau belum
/// ada output baru dan proses masih berjalan.
pub fn read(id: &str, since: u64, wait_ms: u64) -> Result<Chunk, String> {
    let s = find(id)?;
    let deadline = Instant::now() + Duration::from_millis(wait_ms.min(MAX_WAIT_MS));
    let mut st = lock(&s.shared.state);
    loop {
        if since < st.end() || st.exit.is_some() {
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        st = s
            .shared
            .cv
            .wait_timeout(st, deadline - now)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    let (start, bytes, truncated) = st.slice_from(since, MAX_READ);
    let next = start + bytes.len() as u64;
    Ok(Chunk {
        next,
        data: B64.encode(bytes),
        truncated,
        exited: if next == st.end() { st.exit } else { None },
    })
}

/// Menghentikan proses sesi dan membuangnya dari daftar.
pub fn kill(id: &str) -> Result<(), String> {
    let s = lock(sessions())
        .remove(id)
        .ok_or_else(|| "sesi terminal tidak ditemukan".to_string())?;
    let _ = lock(&s.killer).kill();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_membuang_yang_terlama_dan_menghitung_nomor_urut() {
        let mut st = State::default();
        st.push(b"abcdef", 4);
        assert_eq!((st.base, st.end()), (2, 6));
        let (start, bytes, truncated) = st.slice_from(0, 100);
        assert_eq!((start, bytes, truncated), (2, &b"cdef"[..], true));
        let (start, bytes, truncated) = st.slice_from(4, 100);
        assert_eq!((start, bytes, truncated), (4, &b"ef"[..], false));
        // Klien yang "di depan" tidak membuat panik.
        let (start, bytes, _) = st.slice_from(99, 100);
        assert_eq!((start, bytes.len()), (6, 0));
        // Batas ukuran satu balasan.
        let (_, bytes, _) = st.slice_from(2, 3);
        assert_eq!(bytes, b"cde");
    }

    #[cfg(unix)]
    mod unix {
        use super::*;

        fn sh(cols: u16, rows: u16) -> TermInfo {
            create(CreateOptions {
                cwd: Some("/tmp".into()),
                shell: Some("/bin/sh".into()),
                cols,
                rows,
                origin: Origin::User,
            })
            .unwrap()
        }

        /// Membaca sampai `needle` muncul di output, atau gagal setelah 10 detik.
        fn read_until(id: &str, needle: &str) -> String {
            let mut since = 0;
            let mut all = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                let c = read(id, since, 200).unwrap();
                since = c.next;
                all.extend(B64.decode(c.data).unwrap());
                let text = String::from_utf8_lossy(&all).to_string();
                if text.contains(needle) {
                    return text;
                }
                if c.exited.is_some() {
                    break;
                }
            }
            panic!("'{needle}' tidak muncul; output: {}", String::from_utf8_lossy(&all));
        }

        #[test]
        fn perintah_berjalan_dan_outputnya_terbaca() {
            let t = sh(80, 24);
            write(&t.id, "echo flow12-$((20+22))\n").unwrap();
            read_until(&t.id, "flow12-42");
            kill(&t.id).unwrap();
        }

        #[test]
        fn ukuran_terminal_diteruskan_dan_bisa_diubah() {
            let t = sh(100, 30);
            write(&t.id, "stty size\n").unwrap();
            read_until(&t.id, "30 100");
            resize(&t.id, 90, 25).unwrap();
            write(&t.id, "stty size\n").unwrap();
            read_until(&t.id, "25 90");
            kill(&t.id).unwrap();
        }

        #[test]
        fn kode_keluar_dilaporkan_setelah_semua_output_terbaca() {
            let t = sh(80, 24);
            write(&t.id, "echo selesai-dulu; exit 3\n").unwrap();
            let mut since = 0;
            let mut out = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(10);
            let code = loop {
                assert!(Instant::now() < deadline, "sesi tidak berakhir");
                let c = read(&t.id, since, 200).unwrap();
                since = c.next;
                out.extend(B64.decode(c.data).unwrap());
                if let Some(code) = c.exited {
                    break code;
                }
            };
            assert_eq!(code, 3);
            assert!(String::from_utf8_lossy(&out).contains("selesai-dulu"));
            assert!(write(&t.id, "x").is_err(), "tulis ke sesi selesai harus ditolak");
            let info = list().into_iter().find(|i| i.id == t.id).unwrap();
            assert!(!info.running);
            assert_eq!(info.exit_code, Some(3));
            kill(&t.id).unwrap();
        }

        #[test]
        fn kill_menghentikan_proses_dan_membuang_sesi() {
            let t = sh(80, 24);
            write(&t.id, "sleep 100\n").unwrap();
            kill(&t.id).unwrap();
            assert!(read(&t.id, 0, 0).is_err());
            assert!(kill(&t.id).is_err());
        }

        #[test]
        fn pemasangan_ulang_memutar_ulang_buffer() {
            let t = sh(80, 24);
            write(&t.id, "echo jejak-lama\n").unwrap();
            read_until(&t.id, "jejak-lama");
            // "UI baru" memulai lagi dari 0 dan tetap melihat output lama.
            read_until(&t.id, "jejak-lama");
            kill(&t.id).unwrap();
        }

        #[test]
        fn folder_awal_dipakai_dan_yang_tidak_ada_jatuh_ke_home() {
            let t = sh(80, 24);
            assert_eq!(t.cwd, "/tmp");
            kill(&t.id).unwrap();
            let t = create(CreateOptions {
                cwd: Some("/folder/yang/tidak/ada".into()),
                shell: Some("/bin/sh".into()),
                cols: 80,
                rows: 24,
                origin: Origin::Mcp,
            })
            .unwrap();
            assert_eq!(t.cwd, home_dir().display().to_string());
            assert_eq!(t.origin, Origin::Mcp);
            kill(&t.id).unwrap();
        }
    }
}
