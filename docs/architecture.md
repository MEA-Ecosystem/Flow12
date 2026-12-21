# Arsitektur Flow12

## Gambaran Besar

> Status: daemon, IPC, dan aplikasi desktop versi pertama sudah ada. Detail yang berbeda dari rancangan awal:
> - IPC hanya punya tiga perintah (`ping`, `run`, `stop`), satu baris JSON per permintaan. UI membaca dan menyimpan file workflow sendiri, dan daemon memuat ulang file tiap 2 detik.
> - Sejak itu IPC bertambah (`alert`, `auth`, dan `events` untuk log langsung lewat polling; lihat `core/daemon/src/ipc.rs` dan `live_log.rs`).
> - Daemon adalah file program aplikasi yang sama, dijalankan dengan argumen `--daemon` (atau `flow12d daemon` untuk development), bukan binary terpisah.

Flow12 terdiri dari **dua proses terpisah** yang berjalan independen satu sama lain:

```
┌─────────────────────────┐         IPC (local socket)        ┌──────────────────────────┐
│       apps/desktop       │ <────────────────────────────────> │       core/daemon         │
│   (Tauri + React)        │                                     │      (flow12d)            │
│                          │                                     │                            │
│  - Kanvas drag-drop      │                                     │  - Scheduler (cron)        │
│  - Editor node/workflow  │                                     │  - File watcher            │
│  - Viewer log eksekusi   │                                     │  - Execution engine        │
└─────────────────────────┘                                     │  - Semua node action        │
                                                                   └──────────────────────────┘
```

## Kenapa Dipisah Jadi Dua Proses?

Ini keputusan arsitektur paling fundamental di Flow12. Alasannya:

1. **Workflow harus tetap jalan walau UI ditutup.** Kalau logic eksekusi nempel di proses UI, nutup window = semua automasi terhenti. Itu bukan pengalaman "beneran dipakai harian" yang diinginkan.
2. **Robustness.** Daemon sebagai proses independen bisa di-restart sendiri, auto-start saat OS boot, dan tidak crash ikut-ikutan kalau UI bermasalah (atau sebaliknya).
3. **Keamanan & batas tanggung jawab yang jelas.** UI nggak pernah akses filesystem/shell command langsung — semua permintaan itu lewat daemon, yang jadi satu titik kontrol untuk apa yang boleh dieksekusi.

## Komponen

### `core/daemon` (binary: `flow12d`)

Ditulis dalam Rust. Tanggung jawab:

- Menyimpan definisi workflow (dibaca dari file lokal, lihat [file-conventions.md](file-conventions.md))
- Scheduler: menjalankan workflow sesuai trigger (manual, cron, file watch)
- Execution engine: menjalankan setiap node secara berurutan sesuai graph yang didefinisikan
- Menyediakan log setiap eksekusi
- Mendengarkan IPC dari `apps/desktop` untuk perintah seperti "jalankan workflow ini sekarang", "ambil log terbaru", dst.

Daemon ini **tidak membuka port jaringan apa pun**. Komunikasi dengan UI memakai Unix domain socket (Linux/macOS) atau named pipe (Windows) — lokal ke mesin itu sendiri, tidak exposed ke jaringan.

### `apps/desktop` (Tauri + React)

Tanggung jawab:

- Kanvas visual untuk menyusun node jadi workflow (pakai React Flow)
- Mengirim definisi workflow yang disusun user ke daemon (lewat IPC via Tauri command)
- Menampilkan status & log eksekusi dari daemon secara real-time
- Tray icon untuk kontrol cepat (lihat status daemon, buka UI, matikan daemon)

UI ini **tidak pernah mengeksekusi node action secara langsung** — semua eksekusi node (shell command, file I/O, HTTP request) terjadi di sisi daemon.

## Terminal Terintegrasi (`core/daemon/src/term.rs`)

Panel terminal di bagian bawah aplikasi (Ctrl+`). Sesinya adalah shell sungguhan di dalam PTY yang **hidup di daemon**, sesuai prinsip bahwa UI tidak pernah menjalankan shell sendiri:

```
Terminal.jsx (xterm.js) --invoke--> src-tauri (jembatan tipis) --IPC--> daemon: term.rs (PTY + ring buffer)
```

- IPC tetap satu-permintaan-satu-balasan: `TermCreate`, `TermWrite`, `TermResize`, `TermKill`, `TermList`, dan `TermRead { since, wait_ms }`. `TermRead` bersifat long-poll: menunggu sampai ada output baru (maks. 5 detik), jadi ketikan terasa langsung tanpa koneksi streaming.
- Output disimpan sebagai byte mentah (base64 di IPC) dengan nomor urut yang naik terus, di ring buffer 256 KB per sesi. UI yang dibuka ulang memasang diri lagi dari `since = 0` dan melihat output terakhir. Sesi tidak ikut mati saat jendela ditutup, tapi hilang kalau daemon berhenti.
- Daemon lama yang belum mengenal perintah terminal dijawab sebagai `daemon_lama` (sama seperti log real-time), dan UI meminta daemon dimulai ulang.
- Rencana tahap 2: server MCP memanggil modul yang sama dan membuat sesi dengan `origin = mcp`. Kebijakan izin untuk AI dipasang di satu tempat (`term.rs`). Lihat keputusan #20 di [decisions.md](decisions.md).

## Terminal untuk AI (`core/daemon/src/mcp_terminal.rs`, `term_ai.rs`)

AI bisa memakai terminal lewat alat MCP `terminal_open`, `terminal_run`, `terminal_send`, `terminal_read`, `terminal_list`, `terminal_close`, baik AI lokal (stdio) maupun AI jarak jauh (HTTP). Sesinya adalah sesi terminal biasa dengan `origin = mcp`, jadi user melihatnya sebagai tab bertanda "AI" di panel terminal.

```
AI lokal  --stdio--> flow12d mcp ---\
                                     +--IPC--> daemon: term.rs (sesi PTY)
AI web --HTTPS--> mcp_http (daemon) -/
        izin dibaca dari terminal-ai.json di tiap panggilan
```

Izin dipilih user di aplikasi (lihat [decisions.md](decisions.md) #21): centang AI lokal, centang AI jarak jauh, dan batas folder opsional. Semua mati secara bawaan. Alat `terminal_*` hanya muncul di `tools/list` untuk jenis AI yang dicentang, dan dicek lagi tiap panggilan. Tidak ada dialog persetujuan per perintah.

- **Hanya sesi milik AI:** terminal user tidak bisa dilihat atau diketik AI. Maksimal 4 terminal AI sekaligus.
- **Batas folder (opsional):** terminal dibuka di folder yang diizinkan; `terminal_run` memeriksa folder aktif sebelum dan sesudah perintah dan mengembalikannya kalau di luar. Ini menjaga folder kerja, bukan sandbox.
- **Output ke AI** dibersihkan dari escape ANSI, disensor (nilai secret dan pola token yang sama dengan alat workflow), dan dipotong (16.000 karakter, bagian tengah dibuang).

`terminal_run` mengetik perintah yang dibungkus penanda awal dan akhir acak, lalu membaca output sampai penanda akhir (berisi kode keluar). Shell yang didukung: bash, zsh, sh/dash. PowerShell belum didukung.

## Alur Data Workflow

1. User menyusun node di kanvas → tersimpan sebagai file workflow (JSON) lokal
2. Daemon membaca file workflow tersebut, menyiapkan trigger sesuai definisinya
3. Trigger terpenuhi (manual/jadwal/file berubah) → daemon menjalankan node satu per satu sesuai urutan graph
4. Setiap hasil eksekusi dicatat ke log
5. UI (jika sedang dibuka) menampilkan progres & hasil secara real-time lewat IPC

## Secret & Variable Global (`core/daemon/src/variables.rs`)

Pengecualian kecil pada pemisahan di atas: untuk CRUD metadata variable (daftar, buat/ubah, hapus — **bukan** eksekusi node), `apps/desktop` memanggil `VariableStore` langsung lewat Tauri command (`list_variables`, `set_variable`, `delete_variable`), sama seperti UI membaca/menyimpan file workflow sendiri. Resolusi nilai variable saat workflow benar-benar berjalan (`{{var.NAMA}}` → nilai aslinya) tetap sepenuhnya di sisi daemon, lewat `executor::render()` — konsisten dengan prinsip "UI tidak pernah mengeksekusi node action secara langsung" di atas.

Nilai secret tersimpan di penyimpanan kredensial bawaan OS lewat crate `keyring` (bukan file biasa), dan baik UI maupun daemon mengaksesnya langsung lewat `keyring` tanpa perlu lewat IPC khusus — keduanya berjalan di sesi OS yang sama sehingga sama-sama punya akses. Lihat [node-reference.md](node-reference.md#secret--variable-global) untuk penjelasan dari sudut pandang pengguna.

## Node Sebagai Unit Eksekusi

Setiap node punya kontrak input/output yang jelas (lihat [node-reference.md](node-reference.md)). Node Condition memungkinkan percabangan logic tanpa perlu kode manual — ini yang menggantikan kebutuhan "nulis script berulang" yang disebutkan di awal konsep proyek ini.
