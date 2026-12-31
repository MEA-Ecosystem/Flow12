# Changelog

Semua perubahan penting pada proyek ini akan didokumentasikan di file ini.

Format mengikuti [Keep a Changelog](https://keepachangelog.com/), dan proyek ini menggunakan [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Ditambahkan
- Node browser Pilih dropdown, Tunggu elemen, dan Simpan screenshot
- Node Tunggu persetujuan: workflow berhenti sampai disetujui di aplikasi (atau `flow12d approve`)
- Linux: tombol Setujui/Tolak langsung di notifikasi desktop

## [1.0.0] - 2026-12-30

### Ditambahkan
- Browser khusus AI (tahap 1): profil terpisah per akun, izin AI lokal/jarak jauh mati secara bawaan, tool MCP `browser_*`, dan perintah `flow12d browser` (termasuk pasang Chrome dengan konfirmasi)
- Dependensi `tungstenite` untuk DevTools Protocol
- Halaman Pengaturan → Browser AI: pasang browser, kelola profil, tampilan langsung, jeda, ambil alih, dan stop
- Node workflow Buka halaman, Klik, Isi form, dan Ambil teks; `browser_read` kini memuat label serta status radio/checkbox

## [0.6.0] - 2026-12-24

### Ditambahkan
- Mode Bayangan (dry run): uji satu node, beberapa node, atau seluruh workflow tanpa efek nyata. Shell, HTTP, Python, perubahan file, pesan, clipboard, dan variabel hanya disimulasikan; secret tidak dibuka untuk mengisi template
- Tampilan khusus Mode Bayangan di aplikasi desktop; menu yang berefek dikunci dan editan selama uji tidak disimpan
- Debug: jalankan workflow node demi node, pasang breakpoint, dan ubah input sebelum lanjut. Debug aman tersedia di aplikasi, MCP, dan CLI; Debug asli (efek nyata) hanya di aplikasi
- Ulang dari node yang gagal, tanpa menjalankan lagi node yang sudah berhasil. Di dalam ForEach, Parallel, TryCatch, atau While, seluruh blok diulang
- Tool MCP `shadow_open`, `shadow_run`, `shadow_close`, `debug_start`, `debug_next`, `debug_stop`, dan `resume_run`
- Perintah `flow12d shadow`, `flow12d debug`, dan `flow12d resume`

### Keamanan
- Selama Mode Bayangan aktif di aplikasi, AI tidak bisa menjalankan, mengubah, atau menghapus apa pun, termasuk terminal
- Untuk workflow yang belum disetujui, pembacaan file oleh AI dalam mode bayangan ikut disimulasikan
- Mode bayangan yang dibuka AI berakhir sendiri setelah 30 menit tidak dipakai

## [0.5.0] - 2026-12-23

### Ditambahkan (mode server, tahap awal)
- Mode server mendukung ARM64 selain x86_64; syaratnya Ubuntu 22.04+ atau Debian 12+
- `flow12d remote tunnel on|off` dan `remote cloudflared install`, supaya quick tunnel bisa diatur tanpa aplikasi desktop
- `install-server.sh` dan service systemd `flow12d`; rilis menyertakan binary daemon Linux (lihat `docs/server.md`)
- `flow12d secrets use-file`: secret disimpan di `secrets.json` (izin 0600, tidak terenkripsi) untuk server tanpa keyring. Hanya Linux/macOS
- Perintah `flow12d var`, `enable`, `disable`, `import`, dan `history`; daftar workflow kini menampilkan status aktif

### Diperbaiki
- Daemon di server tanpa `notify-send` tidak lagi mencatat susulan jadwal sebagai kegagalan; saran perintah di server memakai `sudo flow12`
- Peringatan keliru "isian 'catch_up' tidak dikenal" saat nilainya `skip`

## [0.4.0] - 2026-12-22

### Ditambahkan
- Susul jadwal terlewat: tiap node Jadwal punya pilihan Lewati (bawaan), Jalankan sekali, atau Jalankan semua (maks. 10, paling jauh 32 hari), dengan notifikasi ringkasan
- Perubahan perilaku: setelah komputer tidur, jadwal terlewat sekarang mengikuti pilihan itu (sebelumnya selalu jalan sekali)

## [0.3.1] - 2026-12-22

### Pembaruan otomatis
- Aplikasi memeriksa rilis baru, menampilkan catatan rilis, mengunduh, lalu memasang setelah disetujui. Pengguna 0.3.0 ke bawah perlu memasang manual sekali

### Keamanan dan ketahanan data
- Workflow disimpan secara atomik (file sementara lalu rename)
- Isi lama dicadangkan ke `<data_dir>/backups/<id>/` sebelum ditimpa atau dihapus (20 terbaru)
- CSP diaktifkan di aplikasi desktop

### Ditambahkan (PowerShell di terminal AI)
- Terminal untuk AI kini mendukung **PowerShell** (`powershell.exe` dan `pwsh`), termasuk batas folder kerja. Khusus sesi AI, PowerShell dibuka tanpa profil dan tanpa PSReadLine; terminal milikmu tidak berubah. Setelah memperbarui, mulai ulang daemon

### Ditambahkan (tombol khusus di terminal AI)
- `terminal_send` menerima `keys`: tombol bernama (`ctrl_c`, `ctrl_d`, `ctrl_z`, `esc`, `tab`, `enter`, panah, dan lainnya), karena sebagian aplikasi AI membuang karakter kontrol dari `input`

### Ditambahkan (workflow di dalam workflow)
- **Node "Jalankan workflow" (`SubWorkflow`)**: sebuah workflow bisa memanggil workflow lain sebagai satu langkah. Yang disimpan hanya ID workflow anak, bukan salinan, jadi anak dibaca dari file aslinya setiap kali jalan: diedit di satu tempat, langsung berlaku di semua induk. Data masuk node menjadi input workflow anak, output akhir anak menjadi output node
- **Tampilan folder** di daftar workflow: induk di atas, anaknya bersarang dan bisa dibuka/ditutup. Diturunkan dari node SubWorkflow (tidak ada data baru di disk); anak yang dipakai beberapa induk muncul di tiap induknya
- Di node: tombol **Buka workflow asli** (anak hanya bisa diedit di sana), nama anak terkini, dan peringatan kalau anak hilang atau belum diperiksa
- Langkah anak tercatat di eksekusi induk yang sama dengan awalan nama anak (`Anak › langkah`)
- Aturan: workflow tidak boleh memanggil dirinya sendiri (langsung atau lewat workflow lain; ditolak saat disimpan), maksimal 8 tingkat, workflow yang masih dipakai sebagai anak tidak bisa dihapus (aplikasi dan MCP), dan anak yang menunggu pemeriksaan (dibuat/diubah AI atau diimpor) tidak dijalankan induknya. Anak boleh nonaktif

## [0.3.0] - 2026-12-20

### Ditambahkan (node baru)
- **4 node baru**: `TriggerWebhook` (pemicu lewat `POST /hook/<path>?key=<kunci>`, kunci dari variable `secret_var`, butuh akses jarak jauh menyala), `Notify` (notifikasi desktop), `SetVariable` (tulis variable plaintext; menolak variable rahasia), dan `TryCatch` (jalur `body` dengan penanganan error lewat `on_error`). Semuanya tersedia di editor, Inspector, dan alat MCP (`NODE_GUIDE`)

### Ditambahkan (terminal untuk AI)
- **AI bisa memakai terminal lewat MCP**, baik AI di komputer ini maupun AI web jarak jauh (`terminal_open`, `terminal_run`, `terminal_send`, `terminal_read`, `terminal_list`, `terminal_close`). Pilihannya di tanganmu, seperti izin workflow: Pengaturan, MCP, Terminal untuk AI. Centang AI lokal, centang AI jarak jauh, dan opsional batasi folder kerja AI. Semua mati secara bawaan, dan tidak ada persetujuan per perintah di jendela Flow12 (aplikasi AI sudah meminta izinmu). Terminal buatan AI tampil sebagai tab bertanda AI, dan AI tidak bisa menyentuh terminal milikmu. Mendukung bash, zsh, dan sh; PowerShell belum didukung. Setelah memperbarui, mulai ulang daemon

### Ditambahkan (terminal)
- **Terminal terintegrasi** ala VSCode: panel di bagian bawah (Ctrl+`, atau tombol Terminal di rail), beberapa tab, ukuran panel bisa diseret, warna mengikuti tema. Shell sungguhan di dalam PTY, jadi `vim`, `htop`, warna, dan Ctrl+C berfungsi seperti terminal biasa. Sesi hidup di daemon: menutup jendela tidak mematikan shell, dan membuka lagi memperlihatkan output terakhir. Ctrl+Shift+C/V untuk salin dan tempel. Setelah memperbarui aplikasi, matikan lalu nyalakan lagi daemon agar mengenali perintah terminal

### Diubah (MCP)
- `set_workflow_enabled` dan `delete_workflow` kini standar seperti alat lain: parameter `user_approved` dihapus, jadi bisa dipanggil dari aplikasi AI web tanpa isian tambahan. Pengamannya adalah dialog konfirmasi alat bawaan aplikasi AI; daftar izin akses jarak jauh dan status `pending_review` (workflow buatan AI tetap nonaktif sampai diaktifkan) tidak berubah
- `create_workflow` dan `update_workflow` kini juga tersedia untuk AI jarak jauh (konektor claude.ai). Persetujuan tetap di tangan user: hasilnya selalu nonaktif + `pending_review`, dan dialog persetujuan alat dari konektor ikut berlaku. `update_workflow` mengikuti daftar izin jarak jauh seperti alat lain
- `get_guide` tanpa topik menjadi ringkasan hemat token (konsep, daftar jenis node, alat); isian rinci lewat alat baru `get_node_help` (beberapa jenis node sekaligus, maks. 8) supaya jumlah panggilan dan token turun

### Diubah (tampilan)
- Tombol **Jalankan** berupa pil tonal tipis dengan lingkaran play, petunjuk `Ctrl ↵`, dan garis progres tipis saat berjalan
- Titik koneksi node tidak lagi berkedut saat di-hover: pembesaran dipindah ke lapisan visual (`::before`) sehingga `transform` bawaan React Flow tidak tertimpa; area sentuh diperlebar dan `connectionRadius` dinaikkan agar sambungan menempel dari jarak lebih jauh
- Scrollbar tipis dan baru terlihat saat area yang bisa digulir disentuh mouse
- Rail kiri hanya berisi ikon (nama muncul sebagai tooltip). Tombol **Daemon** memakai warna ikon (hijau menyala, merah mati) tanpa titik, dan langsung menyalakan atau mematikan tanpa pop up. Pengaturan baru **Minta konfirmasi sebelum menyalakan atau mematikan daemon** mengembalikan dialog konfirmasi
- Pengaturan, Secret, dan Tentang menjadi panel melayang yang menutup saat klik di luar (form variable yang sedang terbuka dipertahankan)
- Status workflow berupa kontrol segmented **Aktif | Nonaktif**; menu di samping judul workflow memuat Simpan, Impor, Ekspor, Pintasan, dan Hapus
- Beranda: **Workflow baru** menjadi satu tombol dengan menu (kosong, dari contoh, impor dari file)
- Memperbaiki ukuran kotak centang "Ikuti terbaru" di log langsung

### Ditambahkan
- **Alat MCP yang lebih lengkap**: `get_workflow`, `get_run`, `get_guide`, `set_workflow_enabled`, `create_workflow`, `update_workflow`, plus petunjuk server. Hasil eksekusi yang gagal kini ditandai error dengan `failed_node`, `error`, `exit_code`, `stderr`; output dipendekkan (riwayat ringkas, `entities` Telegram dibuang); secret disensor sebelum dipotong, termasuk di riwayat lama dan definisi workflow. Workflow buatan atau ubahan AI selalu nonaktif dan berlabel "Perlu diperiksa" sampai kamu mengaktifkannya sendiri di aplikasi; hasil impor ikut berlabel sama (keputusan #18)
- **Mode Normal + Tailscale** untuk MCP jarak jauh: Flow12 mendeteksi Tailscale, membantu login, lalu menyalakan, menyalakan ulang, dan mematikan Funnel dari Pengaturan; alamat `*.ts.net` terisi otomatis. Tailscale dipasang user sendiri (butuh hak administrator); Flow12 menampilkan petunjuk dan tombol ke halaman unduhan resmi. Konfigurasi Funnel/Serve milik orang lain tidak ditimpa (keputusan #17)
- **Mode Normal + Cloudflare** untuk MCP jarak jauh: tempel token tunnel dari dashboard Cloudflare, isi host publik, lalu Nyalakan, Nyalakan ulang, atau Matikan dari Pengaturan tanpa terminal. Ada petunjuk langkah demi langkah di aplikasi. Token tersimpan hanya di komputer ini dan disensor dari log; CLI: `flow12d remote tunnel-token`, `flow12d remote named <on|off>` (keputusan #16)
- **Mode koneksi MCP jarak jauh** (fondasi): pilihan **Coba cepat** (quick tunnel cloudflared tanpa akun, alamat berganti) dan **Normal** (tunnel milik akun Cloudflare atau Tailscale, alamat tetap) di Pengaturan, juga lewat `flow12d remote mode <try|normal>` dan `flow12d remote provider <cloudflare|tailscale>`. File pengaturan lama otomatis berstatus Coba cepat. Pindah ke Normal menghentikan quick tunnel. Pemasangan dan penyalaan tunnel Normal dari UI menyusul (keputusan #15)
- **Tunnel dari UI**: setelah cloudflared terpasang, tombol **Nyalakan tunnel**, **Nyalakan ulang**, dan **Matikan** di Pengaturan. Daemon yang menjalankan cloudflared, membaca alamat `trycloudflare.com` dari keluarannya, dan mengisinya ke Host publik sehingga URL konektor muncul sendiri. Status tampil di UI (menyambung, hidup, atau gagal beserta alasannya; gagal dicoba lagi tiap 15 detik). Menyalakan butuh persetujuan lewat dialog, tunnel ikut mati bersama daemon, dan alamatnya dibersihkan saat tunnel berhenti
- Pemasangan **cloudflared** dari Pengaturan (Windows, macOS, Linux): mendeteksi yang sudah terpasang, lalu "Pasang cloudflared" menampilkan rencana (versi, sumber, ukuran, folder tujuan) dan baru mengunduh setelah disetujui. SHA256 program dicocokkan dengan catatan rilis resmi; tidak cocok atau tidak ada berarti dibatalkan. Memakai feed rilis sebagai cadangan kalau API GitHub kena batas permintaan. Salinan yang dipasang Flow12 bisa dihapus dari UI; yang sudah ada di komputer tidak disentuh (keputusan #14)
- Pengaturan **MCP jarak jauh** di halaman Pengaturan: saklar aktif, port, host publik dari tunnel, URL konektor yang bisa disalin, token (disembunyikan, ada tombol tampilkan, salin, dan buat ulang), dan daftar centang workflow yang boleh dipakai AI. Perubahan ditulis ke `remote-access.json` dan daemon menyesuaikan servernya sendiri, jadi tidak ada IPC baru dan pengaturan bisa diubah saat daemon mati. Status menunjukkan apakah server benar-benar sedang melayani port itu; token tidak pernah ikut dalam status
- Eksekusi multi-thread: node **Ulangi tiap item** (ForEach, satu jalur untuk tiap item, bisa 1 sampai 16 item sekaligus) dan **Jalankan bersamaan** (Parallel, beberapa jalur sekaligus lalu digabung jadi array JSON)
- Node **Pilih jalur** (Switch, bercabang ke banyak jalur menurut sebuah nilai) dan **Tunggu** (Delay)
- Editor: kartu node mendukung banyak jalur keluar; sambungan yang membuat dua jalur berjalan berbagi node ditolak sejak awal
- Log langsung dan riwayat memberi nomor putaran pada langkah di dalam ForEach (misalnya `Kali [3]`)
- Server MCP lewat HTTP untuk AI berbasis web (mis. konektor kustom Claude): mati secara bawaan, hanya mendengarkan 127.0.0.1, dijangkau lewat tunnel buatan user (Cloudflare Tunnel, Tailscale Funnel, dll.) dan dijaga token `Bearer` acak, pemeriksaan `Host`/`Origin`, serta daftar izin per workflow. Diatur lewat `flow12d remote status|enable|disable|token [new]|port|host|serve|list|allow|deny` (`remote-access.json`, 0600); daemon menyesuaikan server tiap beberapa detik
- Sesi login MEA diperbarui otomatis lewat refresh token dan ditulis atomik; sesi yang ditolak server dihapus supaya UI meminta login ulang

### Diubah
- `NodeRunner` kini harus `Sync` dan pengamat peristiwa eksekusi harus `Send` (jalur anak berjalan di thread terpisah)
- Node di kanvas yang gagal di salah satu putaran ForEach tetap tampil gagal, dan tab Hasil menampilkan langkah yang gagal

## [0.2.1] - 2026-12-15

### Ditambahkan
- Log eksekusi langsung: tab Langsung di Execution Console menampilkan tiap node saat mulai, diulang, dan selesai; node di kanvas berputar selagi berjalan. Berlaku juga untuk eksekusi dari jadwal dan pantau file. Permintaan IPC baru `Events` (polling); isinya hanya di memori daemon (500 peristiwa terakhir), riwayat tetap di `flow12d.log`
- Pasang dan perbarui lewat terminal (`install.sh`, `install.ps1`)
- Menu Secret: variable global `{{var.NAMA}}`, nilai secret disimpan di penyimpanan kredensial OS
- Editor node: sisipkan variable lewat tombol `{ }` atau ketik `{{`, plus pasangan kurung/kutip otomatis
- Nilai secret disensor di riwayat, log, peringatan, dan jawaban MCP

### Diperbaiki
- `{{var.NAMA}}` yang berasal dari output node sebelumnya tidak lagi diganti dengan nilai variable
- Keterangan yang keliru bahwa variable plaintext ikut diekspor bersama workflow

## [0.1.1] - 2026-12-13

### Ditambahkan
- Ikon tray: status daemon, mulai/hentikan, dan jalankan workflow; opsi tetap di tray saat jendela ditutup; ikon tray ikut muncul saat login; ikon tray bisa dimatikan; halaman Tentang berisi panduannya
- Node Append File, Move File, Copy File, Delete File, dan Query (ambil nilai dari JSON/CSV)
- Peringatan saat workflow otomatis gagal: notifikasi, alarm berulang, dan perintah kustom
- Batas waktu opsional untuk node Shell Command
- Coba ulang otomatis per node
- Server MCP lokal (stdio) supaya asisten AI bisa melihat dan menjalankan workflow aktif
- Node Transform bisa memakai Python 3 (opsional)
- Pilihan menyalakan daemon otomatis saat login
- Struktur awal proyek (monorepo: `apps/desktop`, `core/daemon`, `docs/`)
- Mesin eksekusi: node dijalankan berurutan, output diteruskan, dicatat ke `logs/flow12d.log`
- Node Shell Command, Baca/Tulis/List File, HTTP Request, Condition, dan Transform
- Trigger jadwal (cron) dan pantau file lewat `flow12d daemon`
- Perintah `new`, `run`, dan `daemon`
- Validasi menolak alur yang berputar
- IPC lokal antara UI dan daemon (Unix socket / named pipe); satu daemon per folder data
- Aplikasi desktop (Tauri + React): kanvas, panel properti, riwayat eksekusi, kontrol daemon
- CI mengunggah installer sebagai artifact
- Halaman awal dengan panduan dan empat contoh workflow siap klik
- Ekspor dan impor workflow sebagai file `.json` (hasil impor selalu nonaktif)
- Pratinjau jadwal cron dan contoh jadwal siap pilih
- Peringatan saat pindah workflow dengan perubahan belum tersimpan
- Panduan memulai (`docs/getting-started.md`)

---

> Tulis perubahan baru di bawah [Unreleased]. Workflow "Naikkan Versi" memindahkannya ke nomor versi baru, dan isinya jadi catatan rilis.
