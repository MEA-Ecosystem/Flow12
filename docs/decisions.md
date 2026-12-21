# Catatan Keputusan Teknis (Decisions)

Dokumen ini mencatat keputusan teknis penting beserta alasannya, supaya kontributor baru paham konteks di balik pilihan yang sudah diambil — dan tidak perlu re-debate dari nol tanpa informasi baru.

Format tiap entri: **Keputusan** → **Alasan** → **Alternatif yang dipertimbangkan**.

---

## 1. Tauri + React, bukan Electron atau Flutter

**Keputusan:** UI desktop dibangun dengan Tauri (shell Rust + webview native) dan React (dengan React Flow untuk kanvas node).

**Alasan:**
- Tauri menghasilkan binary native asli (bukan PWA/web wrapper), memakai webview bawaan OS — ukuran installer jauh lebih kecil dibanding Electron (tidak bundling Chromium)
- Rust di sisi Tauri shell bisa berbagi tipe data/logic dengan `core/daemon` yang juga Rust
- Ekosistem React Flow untuk editor node-based visual jauh lebih matang dibanding opsi setara di Flutter, yang akan memerlukan membangun node editor dari nol

**Alternatif yang dipertimbangkan:**
- *Electron* — ditolak karena ukuran bundle jauh lebih besar dan resource usage lebih berat, kurang cocok untuk app yang "jalan terus di background"
- *Flutter* — rendering native-nya bagus, tapi komunikasi ke daemon Rust perlu FFI tambahan (`flutter_rust_bridge`), dan tidak ada ekosistem node-editor yang siap pakai setara React Flow

---

## 2. Daemon dan UI sebagai dua proses terpisah

**Keputusan:** Eksekusi workflow (`core/daemon`, binary `flow12d`) berjalan sebagai proses independen dari UI, berkomunikasi lewat IPC lokal.

**Alasan:** Lihat penjelasan lengkap di [architecture.md](architecture.md#kenapa-dipisah-jadi-dua-proses). Intinya: workflow harus tetap berjalan walau UI ditutup, dan ini juga memperjelas batas keamanan (semua eksekusi melewati satu titik kontrol).

**Alternatif yang dipertimbangkan:**
- *UI dan logic eksekusi dalam satu proses* (cukup minimize ke tray) — ditolak karena menutup app sepenuhnya akan menghentikan semua automasi yang sedang berjalan, bertentangan dengan tujuan "beneran dipakai harian"

---

## 3. Expression/Transform node pakai JavaScript (bukan Python di v1)

**Keputusan:** Node Transform/Expression di v1 memakai JavaScript, dieksekusi lewat embedded JS engine di dalam daemon Rust (bukan memanggil Node.js eksternal).

**Alasan:** JS adalah bahasa yang paling luas dipahami (termasuk oleh AI assistant yang membantu menyusun expression), dan embedded engine (seperti `rquickjs`/`boa`) tidak memerlukan runtime eksternal terinstall di mesin user.

**Alternatif yang dipertimbangkan:**
- *Python* — direncanakan sebagai tambahan di fase berikutnya (lewat subprocess), bukan dihilangkan. Ditunda di v1 karena membutuhkan Python terinstall di sistem user, yang tidak bisa dijamin ada di semua mesin.

---

## 4. Tidak ada webhook publik di v1

**Keputusan:** Trigger yang didukung v1 hanya Manual, Schedule (cron), dan File Watch. Webhook (menerima HTTP request dari luar) ditunda.

**Alasan:** Mendukung webhook publik memerlukan membuka port/expose ke jaringan atau memakai tunnel service eksternal — bertentangan dengan prinsip inti "tanpa server, tanpa expose apa pun ke jaringan luar" dan menambah kompleksitas keamanan signifikan untuk MVP.

---

## 5. Fitur AI Agent (v2) lewat MCP, bukan model AI bawaan

**Keputusan:** Rencana integrasi AI di v2 tidak menyediakan model AI sendiri di dalam Flow12, melainkan membuat Flow12 bisa diakses sebagai **MCP (Model Context Protocol) server** yang bisa dihubungkan ke AI assistant pilihan user (Claude, dsb).

**Alasan:** Menyediakan model AI sendiri menambah kompleksitas besar (biaya, hosting/inferensi, maintenance) yang bertentangan dengan filosofi "ringan, lokal, tanpa server". Dengan MCP, Flow12 cukup mengekspos workflow/node sebagai *tools* yang bisa dipanggil AI assistant eksternal milik user.

Detail lebih lanjut akan ditambahkan mendekati waktu pengerjaan v2 — lihat [roadmap.md](roadmap.md).

---

## 6. Library daemon: boa, ureq, dan polling

**Keputusan:** JavaScript memakai `boa_engine`, HTTP memakai `ureq`, cron memakai `croner`, dan pantau file memakai polling tiap 2 detik.

**Alasan:** `boa` murni Rust sehingga tidak butuh compiler C di tiap platform. `ureq` kecil dan sinkron, cocok dengan eksekusi satu thread per workflow. Polling berperilaku sama di semua OS dan mudah dites di CI.

**Alternatif yang dipertimbangkan:**
- *rquickjs* — butuh compiler C
- *notify* (event dari OS) — bisa dipakai nanti kalau polling terasa berat untuk folder besar

---

## 7. Daemon dinyalakan oleh aplikasi, satu program dua peran

**Keputusan:** aplikasi desktop menyalakan daemon dengan menjalankan dirinya sendiri memakai `--daemon`. UI dan daemon berkomunikasi lewat socket lokal. Daemon pertama yang membuka socket memenangkan folder data; yang kedua menolak.

**Alasan:** satu file program berarti tidak ada sidecar yang bisa ketinggalan versi, dan installer tetap sederhana. Socket yang sekaligus berfungsi sebagai kunci mencegah dua daemon menjalankan workflow yang sama dua kali.

**Konsekuensi:** daemon tetap hidup setelah jendela ditutup (itu tujuannya), jadi ada tombol Hentikan di UI. Sebelum memperbarui aplikasi, hentikan daemon dulu, terutama di Windows yang mengunci file program yang sedang berjalan.

---

## 8. Workflow hasil impor selalu nonaktif

**Keputusan:** impor selalu membuat workflow baru dengan ID baru dan `enabled = false`.

**Alasan:** workflow bisa menjalankan program dan menulis file. File dari orang lain yang langsung aktif dengan jadwal sama saja dengan menjalankan skrip asing tanpa sempat memeriksanya. ID baru mencegah impor menimpa workflow yang ada.

**Konsekuensi:** user harus mengaktifkan sendiri setelah memeriksa. UI menampilkan pengingat setiap kali impor berhasil.

---

## 9. Auto-start lewat `tauri-plugin-autostart`, mati secara bawaan

**Keputusan:** user bisa memilih daemon menyala saat login. Yang didaftarkan ke OS adalah program yang sama dengan argumen `--tray` (daemon dan ikon tray, tanpa jendela), lewat `tauri-plugin-autostart`.

**Alasan:** tidak perlu jendela maupun izin admin, dan satu pustaka menangani Windows, macOS, dan Linux. Mati secara bawaan karena program yang menyala sendiri harus pilihan user.

**Konsekuensi:** matikan opsi ini sebelum menghapus aplikasi, supaya tidak tertinggal entri startup.

---

## 10. MCP lewat stdio dulu, tanpa URL publik

**Keputusan:** server MCP dijalankan aplikasi AI sebagai proses lokal (`--mcp`), tanpa membuka port. Hanya workflow aktif yang bisa dijalankan.

**Alasan:** workflow bisa menjalankan program dan menulis file. URL publik tanpa autentikasi yang kuat berarti orang lain bisa mengendalikan komputer user.

**Konsekuensi:** AI berbasis web belum bisa terhubung. Dukungan HTTP, kalau dibuat, harus opsional, mati secara bawaan, dan berautentikasi.

---

## 11. Paralelisme lewat node ForEach dan Parallel, bukan graph bebas

**Keputusan:** satu node hanya punya satu `next`. Percabangan yang berjalan bersamaan dilakukan oleh dua node khusus: **ForEach** (satu jalur, banyak item) dan **Parallel** (banyak jalur sekaligus). Keduanya menjalankan jalur anak di thread terpisah (`std::thread::scope`), menunggu semuanya selesai, lalu meneruskan array JSON berisi hasilnya lewat `next`.

**Alasan:** model "satu `next` per node" membuat arti `{{prev.output}}` selalu jelas. Kalau satu node boleh punya banyak penerus atau banyak masukan, harus ada aturan baru untuk "prev yang mana", kapan node penggabung boleh jalan, dan apa yang terjadi kalau sebagian jalur gagal. Dengan fork/join eksplisit, semua itu tertulis di satu node dan terlihat di kanvas. Thread biasa dipilih karena node memanggil kode yang memblokir (proses, file, HTTP, skrip), bukan async.

**Konsekuensi:** jalur anak tidak boleh berbagi node satu sama lain atau dengan jalur lanjutan pemiliknya (ditolak saat validasi). `NodeRunner` harus `Sync`. User yang menulis ke file yang sama dari beberapa jalur bertanggung jawab atas urutannya.

---

## 12. Akses MCP jarak jauh hanya untuk workflow yang diizinkan

**Keputusan:** panggilan MCP dari luar komputer user (`Access::Remote`) hanya boleh melihat dan menjalankan workflow yang tercantum di `remote-access.json`. Daftar kosong secara bawaan, disimpan terpisah dari file workflow, dan diatur lewat `flow12d remote`. AI lokal lewat stdio (`Access::Local`) tidak berubah.

**Alasan:** workflow bisa menjalankan perintah shell dan menulis file. Kalau akun yang terhubung bocor, "semua workflow aktif" berarti penyerang bisa menjalankan semuanya di komputer user. Daftar terpisah tidak ikut ekspor, dan impor selalu membuat ID baru, jadi workflow kiriman orang lain tidak pernah otomatis diizinkan.

**Konsekuensi:** daftar yang rusak diperlakukan sebagai kosong (semua ditolak). ID yang tidak ada dan ID yang tidak diizinkan dijawab sama persis. Transportnya dijelaskan di keputusan 13.

---

## 13. MCP jarak jauh: server HTTP lokal + tunnel buatan user + token Bearer

**Keputusan:** daemon melayani MCP lewat HTTP di 127.0.0.1 (bawaan mati, port 7821, dinyalakan dengan `flow12d remote enable`). AI web mencapainya lewat tunnel yang dipasang user sendiri (Cloudflare Tunnel, Tailscale Funnel, dll.); Flow12 tidak membundel atau menjalankan tunnel. Autentikasinya token acak `Bearer` buatan Flow12 sendiri, bukan token login MEA. Pemeriksaan lain: header `Host` (hanya localhost dan host publik yang diatur user), `Origin` (ditolak kecuali milik host publik), dan daftar izin workflow (keputusan 12). Login MEA tidak disyaratkan.

**Alasan:** konektor AI web menghubungi server dari cloud penyedianya, bukan dari komputer user, jadi server harus terjangkau dari internet. Jalur ini tidak butuh server MEA, perubahan Supabase, atau biaya, dan token tetap lokal. Token MEA tidak dipakai sebagai bearer karena akan ikut melewati tunnel pihak ketiga. Servernya ditulis kecil di atas `std::net` + `httparse`: satu permintaan per koneksi, batas ukuran header/isi, jumlah koneksi, dan waktu baca, tanpa chunked, keep-alive, atau SSE. Balasan JSON biasa (diizinkan Streamable HTTP) supaya jalan juga di tunnel yang tidak mendukung SSE. Kerangka web lengkap sengaja tidak dipakai agar permukaan serangan dan dependensinya kecil.

**Konsekuensi:**
- Login MEA tidak berperan di fitur ini. Kalau suatu hari login harus wajib, yang bisa memaksanya hanya server MEA yang berada di jalur koneksi (jalur relay + OAuth), karena pengecekan di daemon open source bisa dilepas siapa pun.
- Menurut dokumentasi Claude saat ini, jenis autentikasi sebuah konektor tidak bisa diubah setelah dibuat, jadi mengganti token berarti menghapus lalu menambah ulang konektor.
- Autentikasi lewat request header di konektor Claude masih beta untuk sebagian organisasi. Kalau tidak tersedia, hanya `authorized` di `mcp_http.rs` yang perlu diganti.
- Workflow yang berjalan lama menahan satu koneksi sampai selesai; batas waktu tunnel atau klien bisa memutusnya.

## 14. Bantuan memasang cloudflared dari UI: opsional, atas persetujuan, hash wajib cocok

**Keputusan:** keputusan 13 tetap berlaku (Flow12 tidak membundel tunnel dan tidak menjalankannya sendiri), tapi Pengaturan menyediakan bantuan opsional supaya user tidak perlu terminal: mendeteksi `cloudflared` (salinan Flow12, PATH, lokasi pemasangan umum), dan memasangnya atas klik. Sebelum mengunduh, UI menampilkan rencana lengkap (versi, sumber, file, ukuran, folder tujuan, pemeriksaan hash) dan menunggu persetujuan. Unduhan hanya dari rilis resmi `github.com/cloudflare/cloudflared`, disimpan di `<data_dir>/bin/`, dan dipasang hanya kalau SHA256 program cocok dengan catatan rilis; tanpa hash di catatan rilis, pemasangan dibatalkan. Salinan yang sudah ada di komputer tidak disentuh, dan hanya salinan Flow12 yang bisa dihapus dari UI.

**Alasan:** target pengguna adalah pemula; menyuruh membuka terminal dan mengunduh biner dari GitHub adalah hambatan terbesar fitur ini. Pemeriksaan hash dan batas alamat unduhan menjaga agar "klik pasang" tidak berarti "jalankan apa saja dari internet". Detail yang ditemukan lewat uji dengan rilis asli: di catatan rilis, hash Windows dan Linux adalah hash file unduhan, sedangkan hash macOS adalah hash program di dalam arsip `.tgz`, jadi yang diperiksa selalu program yang akan dijalankan. API rilis GitHub tanpa login dibatasi per IP (banyak jaringan seluler berbagi IP), jadi bila gagal dipakai feed Atom rilis yang tidak kena batas itu sebagai cadangan.

**Konsekuensi:**
- Pengguna mempercayai GitHub dan Cloudflare sebagai sumber. Hash dari saluran yang sama melindungi dari file rusak atau CDN yang diubah, bukan dari rilis yang disusupi di sumbernya.
- Dependensi baru di daemon: `sha2`, `flate2`, `tar` (semuanya Rust murni, tanpa kompiler C).
- Windows ARM memakai build amd64 lewat emulasi karena Cloudflare tidak merilis build ARM untuk Windows.
- **Tunnel dijalankan daemon, bukan UI.** UI hanya mencatat niat di `remote-access.json` (`tunnel`, dan `tunnel_generation` untuk minta mulai ulang); `tunnel::Runner` di loop daemon menyamakan proses `cloudflared tunnel --no-autoupdate --url http://127.0.0.1:<port>` dengan niat itu, seperti `Supervisor` untuk server MCP. Alasannya: tunnel tetap hidup walau jendela aplikasi ditutup, dan hanya ada satu pemilik proses. Tunnel hanya jalan kalau MCP jarak jauh aktif dan token ada. Keadaan untuk UI ada di `tunnel-state.json`.
- Alamat `trycloudflare.com` dibaca dari keluaran program lalu ditulis ke `public_host`, dan dihapus lagi saat tunnel berhenti (hanya kalau nilainya masih alamat milik tunnel itu, jadi host buatan user tidak ikut terhapus). Tiap tunnel dinyalakan ulang alamatnya berganti, sehingga konektor di AI harus diedit lagi; ini batas quick tunnel, bukan kekurangan Flow12.
- Gagal berjalan (jaringan, atau tidak dapat alamat dalam 60 detik) dicatat dengan pesan dan dicoba lagi tiap 15 detik, bukan terus-menerus.
- Menyalakan tunnel dari UI selalu lewat dialog persetujuan yang menyebut bahwa port terbuka ke internet, bahwa token tetap dibutuhkan, dan bahwa quick tunnel tanpa akun tidak punya jaminan uptime (pernyataan Cloudflare sendiri di keluaran programnya).
- Tunnel ikut mati bersama daemon yang berhenti dengan wajar. Kalau daemon dimatikan paksa, proses `cloudflared` bisa tertinggal sampai dihentikan manual (alamat lama tetap butuh token); daemon berikutnya membersihkan alamat lama dari `public_host`.

## 15. MCP jarak jauh punya mode koneksi: try dan normal (server menyusul)

**Keputusan:** `remote-access.json` mendapat dua kolom, `mode` dan `provider`. `try` (bawaan, termasuk untuk file lama) memakai quick tunnel cloudflared tanpa akun, dengan alamat yang berganti tiap tunnel dinyalakan. `normal` memakai tunnel milik akun user (`provider`: `cloudflare` atau `tailscale`) dengan alamat tetap. Mode ketiga, `server` (lewat server MEA Ecosystem: akun MEA, batas laju, tier), belum dibuat dan sengaja belum ada di enum: nilai `mode` yang tidak dikenal membuat file dianggap rusak dan semua akses ditolak, bukan diam-diam kembali ke `try`.

**Alasan:** quick tunnel cocok untuk mencoba, tapi alamatnya berubah sehingga konektor di AI harus diedit tiap kali. Pengguna yang memakai fitur ini rutin butuh alamat tetap, dan itu hanya mungkin dengan akun di penyedia tunnel. Tailscale selalu butuh akun, jadi tidak ada versi tanpa akun; Tailscale masuk ke `normal`, bukan `try`.

**Konsekuensi:**
- `tunnel::Runner` hanya menjalankan quick tunnel saat `mode = try`. Pindah ke `normal` menghentikan quick tunnel dan menghapus alamat `trycloudflare.com` miliknya; niat `tunnel` milik user tidak diubah, jadi kembali ke `try` menyalakannya lagi.
- Pindah mode tidak menyentuh host publik yang diisi user sendiri.
- Langkah berikutnya: tunnel bernama Cloudflare lewat token dashboard (5b) dan Tailscale Funnel (5c), keduanya dijalankan daemon dan dikendalikan dari UI seperti quick tunnel sekarang.

## 16. Tunnel bernama Cloudflare: token lewat lingkungan, alamat milik user

**Keputusan:** di mode `normal` + Cloudflare, daemon menjalankan `cloudflared tunnel run` dengan token dari dashboard Cloudflare. Token disimpan di `remote-access.json` (0600, bersama token MCP), tidak pernah masuk ke status UI (hanya `has_tunnel_token`), dan diberikan ke proses lewat variabel `TUNNEL_TOKEN`, bukan argumen, supaya tidak terlihat di daftar proses. Token juga disensor dari keluaran cloudflared sebelum masuk ke pesan galat dan `tunnel-state.json`.

**Alasan:** alamat tetap hanya mungkin lewat akun dan domain milik user, dan token adalah satu-satunya hal yang dibutuhkan agar Flow12 bisa menyalakan, mematikan, dan menyalakan ulang tunnel tanpa terminal. Hostname tidak ada di dalam token, jadi user mengisinya sendiri di Host publik (dipakai juga untuk pemeriksaan header `Host`).

**Konsekuensi:**
- Niat menyalakan tunnel bernama (`named_tunnel`) terpisah dari niat quick tunnel (`tunnel`), jadi pindah mode tidak menyalakan tunnel tanpa persetujuan baru.
- Host publik milik user tidak pernah diubah atau dihapus daemon. Sisa keadaan dari daemon yang mati paksa hanya dibersihkan kalau alamatnya `trycloudflare.com`.
- Tujuan tunnel (`localhost:<port>`) diatur user di dashboard Cloudflare; mengganti Port lokal berarti mengganti tujuan itu juga. Karena itu perubahan port tidak memulai ulang tunnel bernama.
- Tunnel dianggap siap setelah cloudflared melaporkan `Registered tunnel connection`; tanpa itu dalam 60 detik dianggap gagal dan dicoba lagi berjeda.

## 17. Tailscale Funnel: dikendalikan Flow12, tapi tidak dipasang oleh Flow12

**Keputusan:** di mode `normal` + Tailscale, Flow12 memakai program `tailscale` yang sudah terpasang: memeriksa status, membantu login (`tailscale up`, tautannya dibuka di browser), lalu menyalakan `tailscale funnel --bg <port>` dan mematikannya dengan `tailscale funnel --https=443 off`. Alamat `*.ts.net` dibaca dari `tailscale status --json` dan ditulis ke `public_host` (dibersihkan saat Funnel mati). Tidak ada token yang disimpan. Flow12 **tidak memasang** Tailscale: UI menampilkan petunjuk per sistem operasi dan tombol ke halaman unduhan resmi.

**Alasan:** pemasangan Tailscale butuh hak administrator di semua sistem operasi (berbeda dengan cloudflared yang satu berkas biner), dan Flow12 tidak boleh meminta atau menyimpan kata sandi sudo. Setelah terpasang, Funnel bisa dikendalikan tanpa sudo; di Linux perlu satu perintah sekali (`sudo tailscale set --operator=$USER`) yang ditampilkan UI dengan tombol salin. Funnel juga harus diizinkan sekali di akun Tailscale (kebijakan tailnet); tautannya ditangkap dari pesan Tailscale dan ditampilkan.

**Konsekuensi:**
- Funnel hidup di `tailscaled`, bukan proses anak, jadi penyamanya (`FunnelRunner`) menyamakan *konfigurasi* dengan niat user. Semua pemanggilan `tailscale` jalan di thread terpisah dengan batas waktu supaya putaran daemon tidak tertahan.
- Konfigurasi serve/funnel di port 443 yang bukan milik Flow12 (tujuan bukan `127.0.0.1:<port MCP>`, atau ada handler lain) tidak pernah ditimpa; tunnel gagal dengan pesan yang jelas.
- Niat `named_tunnel` dipakai bersama oleh Cloudflare dan Tailscale, dan dimatikan otomatis saat penyedia diganti, jadi tunnel di penyedia baru tidak menyala tanpa persetujuan baru.
- Funnel dicek ulang berkala (30 detik). Saat daemon berhenti dengan wajar, Funnel yang dinyalakan Flow12 ikut dimatikan.
- Hanya tautan `https://*.tailscale.com` yang bisa dibuka dari UI.

## 18. Alat MCP: hasil yang jujur, ringkas, tersensor, dan tulisan AI selalu menunggu persetujuan

**Keputusan:**
- **Hasil jujur.** `run_workflow` mengembalikan `isError: true` kalau eksekusi gagal, dengan `status`, `failed_node`, dan per langkah gagal: `error`, `exit_code`, `stderr` (dan `timed_out`). Langkah berhasil membawa `output`.
- **Ringkas.** Output dirampingkan: JSON dibersihkan dari kunci bising (`entities`, `caption_entities`), array dibatasi 20 item, dan baris serta karakter dibatasi (hasil eksekusi 40 baris/2.000 karakter, riwayat 6 baris/300 karakter). `workflow_history` ringkas (default 5, maksimal 10); detail satu eksekusi lewat `get_run`.
- **Sensor sebelum dipotong.** Nilai secret disensor lagi saat membaca (log lama dan definisi workflow ikut), dan baru setelah itu teks dipotong. Ditambah pola token yang dikenal (token bot Telegram, token MCP `f12_...`) sebagai jaring pengaman untuk token yang diketik langsung di node.
- **Alat baru:** `get_workflow` (isi lengkap, bentuk sederhana dengan key `n1`, `n2`, ...), `get_run`, `get_guide`, `set_workflow_enabled`, `create_workflow`, `update_workflow`. Server mengirim `instructions` saat sambungan dibuka.
- **Tulisan AI menunggu persetujuan user.** `create_workflow` dan `update_workflow` selalu menyimpan workflow nonaktif dengan tanda `pending_review`, termasuk saat mengubah workflow yang tadinya aktif. Tanda itu hanya dihapus saat user mengaktifkan workflow di aplikasi (`save_for_user`); AI tidak bisa menjalankan atau mengaktifkannya (`run_workflow` dan `set_workflow_enabled(true)` menolak). Hasil impor memakai tanda yang sama. Mematikan workflow boleh.
- **Hanya AI di komputer ini yang boleh menulis.** Alat tulis tidak diumumkan dan ditolak untuk akses jarak jauh.

**Alasan:** AI yang bisa menulis workflow bisa menyusun perintah yang menjalankan program di komputer user. Persetujuan harus datang dari user di aplikasi, bukan dari kalimat di percakapan, dan tidak boleh bisa dilewati lewat alat lain (aktifkan, impor, ubah workflow yang sudah disetujui).

**Konsekuensi:** `Workflow` punya kolom `pending_review` (kosong = false, tidak ditulis bila false). UI menampilkan label "Perlu diperiksa" dan banner di editor. Penyimpanan dari UI mengabaikan nilai `pending_review` kiriman klien.

## 19. Tulisan AI jarak jauh, panduan berlapis

- **Konteks:** keputusan #18 ("menunggu persetujuan user") dimaksudkan untuk semua AI, termasuk konektor claude.ai yang punya dialog persetujuan alat sendiri. Implementasi awal keliru membatasi `create_workflow`/`update_workflow` ke `Access::Local`.
- **Keputusan:** kedua alat tersedia juga untuk `Access::Remote` tanpa mekanisme tambahan: hasil selalu nonaktif + `pending_review`, dan `update_workflow` memakai daftar izin jarak jauh seperti `get_workflow` dan `run_workflow` (ID tak ada dan tak diizinkan dijawab sama). Workflow baru dari jauh tidak otomatis masuk daftar izin: user mencentangnya sendiri.
- **Panduan berlapis:** `get_guide` = ringkasan master (+ daftar jenis node); `get_node_help(types[])` = isian rinci beberapa jenis sekaligus. Topik `node` di `get_guide` tetap ada untuk kompatibilitas tapi tidak disarankan.


## 20. Terminal terintegrasi: PTY di daemon, UI hanya klien

- **Konteks:** Flow12 mendapat terminal ala VSCode. Tahap 1 untuk dipakai langsung oleh user; tahap 2 (nanti) agar AI bisa memakainya lewat MCP, di terminal yang sama dengan yang dilihat user.
- **Keputusan:** sesi PTY (crate `portable-pty`) hidup di daemon (`core/daemon/src/term.rs`), bukan di proses Tauri. UI (xterm.js) hanya klien, dan MCP nanti klien kedua yang memakai fungsi modul yang sama. Ini konsisten dengan prinsip "UI tidak pernah menjalankan shell sendiri".
- **Transport:** tidak ada koneksi streaming baru. IPC tetap satu-permintaan-satu-balasan; output dibaca lewat `TermRead { since, wait_ms }` yang menunggu (long-poll, maks. 5 detik) sampai ada output baru, jadi latensi ketikan rendah tanpa mengubah `ipc::serve`. Input lewat `TermWrite`. Output memakai nomor urut byte dan ring buffer 256 KB per sesi, jadi UI yang dibuka ulang bisa memasang diri lagi dan melihat output terakhir.
- **Konsekuensi:** sesi bertahan saat jendela UI ditutup, tapi hilang saat daemon berhenti. Tiap sesi punya `origin` (`user` atau `mcp`) dan semua operasi lewat `term.rs`, supaya kebijakan izin untuk AI (konfirmasi, daftar perintah, batas folder, timeout) kelak dipasang di satu tempat. Terminal milik user tidak butuh konfirmasi.

## 21. Terminal untuk AI: pilihan di tangan user, tanpa persetujuan per perintah

- **Konteks:** setelah terminal untuk user (#20), AI ingin menjalankan perintah di terminal yang sama lewat MCP. AI web (HTTP/tunnel) harus bisa memakainya juga.
- **Keputusan:** mengikuti model izin yang sama dengan workflow untuk AI. User memilih di aplikasi (Pengaturan, MCP, Terminal untuk AI): centang **AI di komputer ini**, centang **AI jarak jauh**, dan opsional **batasi folder kerja AI** ke folder yang dipilih. Semuanya mati secara bawaan, disimpan di `terminal-ai.json`, dan tidak bisa diubah lewat MCP. Alat `terminal_*` hanya ditawarkan untuk jenis AI yang dicentang.
- **Tidak ada persetujuan per perintah di jendela Flow12.** Sempat dibuat lalu dibuang: AI web tidak lewat komputer ini sehingga tidak bisa menunggu dialog, dan itu akar masalah yang sama dengan `user_approved` di alat workflow. Aplikasi AI (mis. dialog konektor) sudah meminta izin user sebelum memanggil alat; Flow12 tidak menambah lapisan kedua.
- **Batas folder = menjaga folder kerja, bukan sandbox.** Terminal dibuka di folder yang diizinkan, dan tiap `terminal_run` memeriksa folder aktif (`pwd -P`) sebelum dan sesudah perintah; kalau di luar, shell dikembalikan dan dicatat di output. Perintah yang langsung menyebut path lain (`rm /etc/x`) tidak dicegah, karena shell memang tidak bisa dibatasi dari luar. Karena ketikan mentah tidak bisa dijaga, `terminal_send` tidak tersedia selama folder dibatasi. Daftar yang memuat `/` berarti tidak dibatasi. Belum diuji di Windows.
- **Tetap dijaga (bukan persetujuan):** AI hanya memakai sesi buatannya sendiri (`origin = mcp`), tidak bisa melihat atau mengetik di terminal milik user; maksimal 4 terminal AI; output dibersihkan dari escape ANSI, disensor (secret dan pola token seperti alat workflow), dan dipotong; lewat tunnel batas waktu satu perintah 90 detik.
- **Cara `terminal_run` tahu perintah selesai:** perintah dibungkus `{ ...; }` dengan penanda awal dan akhir acak yang dicetak shell sendiri. Output diambil persis di antara keduanya, jadi gema ketikan dan prompt (`PS1`/`PS2`) tidak ikut; kode keluar benar, `cd` dan variabel bertahan antar panggilan, dan komentar `#` di akhir perintah aman. Diuji di dash, bash, dan zsh (di zsh komentar interaktif diaktifkan dulu).
- **PowerShell sengaja belum didukung.** Dicoba dengan pwsh 7.5 di Linux: PSReadLine merusak ketikan yang masuk beruntun (muncul potongan memori acak di tengah perintah), bahkan dengan prediksi dimatikan dan input dijeda per baris. Karena yang berjalan bisa berbeda dari yang diminta, PowerShell ditolak dengan pesan jelas, dan sesi PowerShell yang baru dibuat AI langsung ditutup. Belum diuji di Windows (ConPTY). Langkah lanjut yang mungkin: shell khusus AI yang bisa dipilih (Git Bash/WSL), atau menjalankan perintah tanpa PTY.
