# Referensi Node

Daftar node bawaan Flow12 beserta kegunaannya. Dokumen ini akan terus bertambah seiring node baru ditambahkan.

## Trigger Node

Node yang memulai eksekusi sebuah workflow. Setiap workflow harus diawali dengan tepat satu trigger node.

| Node | Deskripsi |
|---|---|
| **Manual** | Workflow hanya berjalan ketika user menekan tombol "Run" di UI |
| **Schedule** | Workflow berjalan otomatis sesuai jadwal cron (misal: setiap hari jam 7 pagi) |
| **File Watch** | Workflow berjalan ketika ada perubahan (file baru/diubah/dihapus) di folder yang dipantau |
| **Kejadian sistem** | Jalan saat daemon mulai (sekali per daemon dijalankan), atau saat baterai turun ke batas (1-99%, bawaan 20) tanpa dicas; memicu sekali sampai baterai pulih, dicek tiap 30 detik. Output: persen baterai |
| **Webhook** | Workflow berjalan saat ada `POST /hook/<path>?key=<kunci>` (atau header `X-Flow12-Key`). Kunci diambil dari variable `secret_var` dan wajib; jalur tak dikenal dan kunci salah sama-sama dijawab 401. Output: isi permintaan. Butuh akses jarak jauh menyala |

## Action Node

| Node | Deskripsi | Input | Output |
|---|---|---|---|
| **HTTP Request** | Mengirim request HTTP (GET/POST/dst) ke URL tertentu | URL, method, header, body | Response body (status di luar 2xx dianggap gagal) |
| **Run Shell Command** | Menjalankan perintah shell/command system | Command, argumen, working directory | stdout (exit code bukan 0 dianggap gagal, disertai stderr) |
| **Read File** | Membaca isi file dari path tertentu | Path file | Isi file |
| **Write File** | Menulis/menimpa isi file ke path tertentu | Path file, konten | Path file yang ditulis |
| **List Files** | Mendapatkan daftar file dalam sebuah folder (opsional filter pola nama) | Path folder, pola filter | Daftar path file, urut abjad, satu per baris |
| **Append File** | Menambahkan teks ke akhir file (tanpa menimpa isi lama) | Path file, konten | Path file |
| **Move File** | Memindahkan atau mengganti nama file/folder | Path asal, path tujuan | Path tujuan |
| **Copy File** | Menyalin file atau folder (rekursif untuk folder) | Path asal, path tujuan | Path tujuan |
| **Delete File** | Menghapus file atau folder | Path, opsi rekursif (untuk folder) | Path yang dihapus |
| **Query (JSON/CSV)** | Mengambil satu nilai dari data JSON atau CSV tanpa menulis expression | Format (json/csv), jalur nilai | Nilai yang ditemukan (string) |
| **Notify** | Notifikasi desktop (judul dan pesan boleh berisi template) | Judul, pesan | Data masuk diteruskan apa adanya |
| **Set Variable** | Menulis variable plaintext dari sebuah nilai (template boleh). Menolak variable rahasia dan nilai yang mengandung isi rahasia | Nama, nilai | Data masuk diteruskan apa adanya |
| **Telegram** | Kirim pesan lewat bot. Bot token dipilih dari variable (nilainya hanya dibaca daemon); chat ID dan pesan boleh template; pesan berisi isi variable rahasia ditolak | Variable token, chat ID, pesan | Data masuk |
| **Discord** | Kirim pesan ke webhook. URL webhook dipilih dari variable; hanya alamat resmi Discord diterima; @everyone/@here dimatikan | Variable URL, pesan | Data masuk |
| **Log** | Mencatat pesan (template boleh) di riwayat run; data diteruskan utuh | Pesan | Data masuk |
| **Archive** | Zip file/folder, atau ekstrak zip. Batas 10.000 entri dan 2 GiB; entri berjalur berbahaya (zip-slip) membatalkan ekstraksi; symlink dilewati | Mode, sumber, tujuan | Path hasil |
| **Clipboard** | Baca atau tulis clipboard lewat program OS (Linux: wl-clipboard/xclip/xsel). Menulis ditolak kalau teks mengandung isi variable rahasia | Mode, teks | Read: isi clipboard. Write: data masuk |

Node browser AI (`Buka halaman`, `Klik`, `Isi form`, `Ambil teks`, `Pilih dropdown`, `Tunggu elemen`, `Simpan screenshot`) memakai profil di Pengaturan → Browser AI. `Tunggu persetujuan` menghentikan alur sampai kamu menekan Setujui; ditolak atau habis waktu dianggap gagal.

## Logic Node

| Node | Deskripsi |
|---|---|
| **Condition** | Mengevaluasi kondisi (if/else) berdasarkan output node sebelumnya, menentukan cabang mana yang dijalankan selanjutnya |
| **Transform** | Mengolah data memakai expression JavaScript atau skrip Python kecil (misal: mengubah format JSON hasil HTTP Request) |
| **Pilih jalur (Switch)** | Bercabang ke banyak jalur: hasil ekspresi dicocokkan dengan daftar nilai, tiap nilai punya jalur sendiri, ditambah jalur "lainnya" |
| **Tunggu (Delay)** | Berhenti beberapa detik (0 sampai 3600), lalu meneruskan data apa adanya |
| **Ulangi tiap item (ForEach)** | Menjalankan satu jalur untuk setiap item data, satu per satu atau beberapa sekaligus (thread terpisah) |
| **Regex** | Mode `find` (cocokan pertama), `all` (array JSON), `replace` (`$1` untuk grup), `test` ("true"/"false"). Mesin linear, tanpa risiko ReDoS. Isian: pola, mode, grup, teks sumber. Output: hasil teks. |
| **Template** | Menyusun teks dari `{{prev.output}}` dan `{{var.NAMA}}` tanpa skrip. Output: teks hasil. |
| **Ulangi selama (While)** | Mengulang jalur `body` selama kondisi JS benar; output tiap putaran jadi data putaran berikut. Gagal kalau melewati `max_iterations` (1-1000, bawaan 100). `interval_secs` 0-3600. Output: data akhir. |
| **Coba & tangani error (TryCatch)** | Menjalankan jalur `body`; kalau gagal, jalur `on_error` jalan dengan pesan error sebagai data, lalu alur lanjut dan eksekusi tetap berhasil. Tanpa `on_error`, error diabaikan |
| **Jalankan bersamaan (Parallel)** | Menjalankan beberapa jalur sekaligus (thread terpisah), menunggu semuanya selesai, lalu menggabungkan hasilnya |

## Perilaku Node

- Tiap node bisa diulang saat gagal (`retries`, maksimal 10, jeda 2, 4, 6 detik dan seterusnya). Hati-hati untuk aksi yang tidak aman diulang, misalnya kirim data lewat POST.
- Node berjalan berurutan, kecuali jalur di dalam **Ulangi tiap item** (kalau diatur sekaligus) dan **Jalankan bersamaan**. Kalau satu node gagal, eksekusi berhenti (lihat bagian **Alur Lanjutan** untuk perilaku di jalur yang berjalan bersamaan).
- `{{prev.output}}` berlaku di argumen dan folder kerja Shell Command, path dan konten node file, serta URL, header, dan body HTTP.
- `{{var.NAMA}}` berlaku di tempat yang sama dengan `{{prev.output}}` di atas — mengambil nilai variable global bernama `NAMA` (lihat bagian **Secret & Variable Global** di bawah). Kalau `NAMA` salah ketik atau belum didaftarkan, node langsung gagal dengan pesan error yang menyebut nama variable tersebut — bukan diganti string kosong secara diam-diam.
- Awalan `~` pada path dibuka ke folder home.
- **Shell Command** menjalankan program langsung tanpa shell. Untuk pipe atau perintah bawaan pakai `sh -c` / `cmd /C`, dan jangan sisipkan `{{prev.output}}` ke dalam skripnya. Batas waktu opsional (`timeout_secs`); kalau lewat, proses beserta anaknya dimatikan.
- **Write File** menimpa file lama dan membuat folder induk.
- **Append File** membuat file (dan folder induk) kalau belum ada, lalu menambahkan konten di akhir.
- **Move File** dan **Copy File** membuat folder induk tujuan otomatis. Copy folder bersifat rekursif.
- **Delete File** menghapus satu file langsung; untuk folder, centang "rekursif" supaya isinya ikut terhapus (tanpa itu, folder harus sudah kosong).
- **Query** membaca `prev` sebagai JSON atau CSV sesuai format yang dipilih. Untuk JSON, jalur dipisah titik dan angka berarti index array (misal `items.0.name`); jalur kosong mengembalikan seluruh data. Untuk CSV, jalur berbentuk `baris.kolom` dengan index mulai dari 0 (baris pertama dianggap header dan dilewati otomatis), kolom boleh berupa nama header atau index angka. Field CSV boleh dikutip dengan `"..."` (tidak mendukung newline di dalam field).
- **HTTP Request** punya batas waktu 30 detik.
- **Condition** dan **Transform** menyediakan `prev` (teks) dan `json` (hasil parse, atau `null`). Condition harus menghasilkan boolean dan meneruskan data apa adanya. Hasil Transform selain string diubah jadi JSON. Putaran JavaScript dibatasi 1.000.000 kali.
- **Transform Python** memakai Python 3 di komputermu (`python3`; di Windows `py` atau `python`). `prev` dan `json` sama seperti JavaScript (`None` kalau bukan JSON). Baris terakhir harus expression dan menjadi hasil; `print()` tidak ikut jadi hasil. Batas waktu 60 detik. Skrip Python punya akses penuh ke komputer, jadi periksa dulu workflow hasil impor sebelum menjalankannya.

## Alur Lanjutan

### Pilih jalur (Switch)

`expression` (JavaScript, tersedia `prev` dan `json`) menghasilkan teks; hasil non-teks diubah jadi JSON, sama seperti Transform. Hasilnya dicocokkan **persis** dengan tiap `value` di `cases`; yang pertama cocok menentukan jalur. Kalau tidak ada yang cocok, alur lewat `default`; kalau `default` juga kosong, alur berhenti di node ini (berhasil). Data diteruskan utuh. Di editor, nilai ditulis satu per baris dan tiap baris jadi satu jalur keluar di kartu node.

### Tunggu (Delay)

`seconds` dibatasi 3600. Data dari node sebelumnya diteruskan apa adanya.

### Ulangi tiap item (ForEach)

- **Data masuk**: array JSON (item teks dipakai apa adanya, nilai lain dikirim sebagai teksnya JSON), atau, kalau bukan array JSON, satu item per baris (baris kosong dilewati). Maksimal 10.000 item.
- **Jalur `isi`** (`body`): dijalankan sekali per item; node pertamanya menerima item sebagai `{{prev.output}}`/`prev`. Jalur berhenti di node yang tidak punya `next`, dan output node terakhirnya jadi hasil item itu.
- **Hasil**: array JSON berisi hasil tiap item, urutannya sama dengan urutan item. Hasil yang berupa JSON valid (angka, objek, array) disisipkan sebagai nilainya; selain itu jadi string. Hasil ini diteruskan ke jalur `lanjut` (`next`), jadi bisa langsung dibaca sebagai `json` di node sesudahnya.
- **`concurrency`** (1 sampai 16, bawaan 1): 1 berarti satu per satu berurutan, item berikutnya tidak dijalankan kalau ada yang gagal. Lebih dari 1 berarti beberapa item diproses bersamaan di thread terpisah; kalau ada yang gagal, item yang belum dimulai tidak dijalankan, tapi yang sedang berjalan diselesaikan.
- Satu item gagal = node ForEach gagal dan eksekusi berhenti.
- Coba ulang per node tetap berlaku untuk node di dalam jalur `isi`, tapi tidak untuk ForEach itu sendiri.
- Di log, langkah di dalam jalur `isi` diberi nomor putaran, misalnya `Kali [3]`; kalau ForEach bersarang, `Kali [2.3]`.

### Jalankan bersamaan (Parallel)

- Tiap jalur di `branches` berjalan di thread sendiri dan menerima data yang sama dengan node Parallel. Editor mendukung 2 sampai 8 jalur (batas engine 32).
- Setelah semua jalur selesai, hasilnya digabung jadi array JSON (urut sesuai nomor jalur, aturan sisip nilai sama seperti ForEach) dan diteruskan ke jalur `lanjut` (`next`).
- Kalau satu jalur gagal, jalur lain tetap diselesaikan, lalu node Parallel gagal dan eksekusi berhenti.

### Jalankan workflow (SubWorkflow)

Menjalankan **workflow lain** sebagai satu langkah, jadi alur yang dipakai berulang cukup dibuat sekali.

- Isian: pilih workflow yang dijalankan. File hanya menyimpan ID-nya; isinya tidak disalin.
- Data masuk node menjadi input node pertama workflow anak. Output akhir anak menjadi output node ini, lalu alur lanjut lewat `next`.
- **Auto sinkron:** anak dibaca dari file aslinya setiap kali dijalankan. Mengedit anak di workflow aslinya langsung berlaku di semua induk yang memakainya. Di node, tombol **Buka workflow asli** membawamu ke sana; isinya tidak bisa diedit dari induk.
- Pemicu anak tidak dipakai saat dipanggil, dan anak boleh nonaktif (hanya dipanggil, tidak dijadwalkan).
- Anak gagal = node ini gagal dan induk berhenti. Langkah anak tampil di log induk dengan awalan `Nama anak ›`. Opsi coba ulang tidak berlaku untuk node ini.
- Tidak boleh berputar (A memanggil B memanggil A), ditolak saat menyimpan. Maksimal 8 tingkat.
- Anak yang belum kamu periksa (dibuat/diubah AI atau diimpor) tidak dijalankan induk sampai kamu membukanya dan mengaktifkannya di aplikasi.
- Workflow yang masih dipakai sebagai anak tidak bisa dihapus. Mengekspor induk tidak ikut membawa anaknya.

### Aturan jalur anak

- Jalur `isi` ForEach dan jalur-jalur Parallel berjalan sendiri sampai habis, jadi **tidak boleh berbagi node** satu sama lain, dan tidak boleh tersambung ke jalur `lanjut` node pemiliknya. Workflow yang melanggar ditolak saat disimpan atau dijalankan, dan editor menolak sambungan seperti itu sejak awal. Untuk menggabungkan hasil, pakai jalur `lanjut`.
- Jalur anak boleh berisi Condition, Switch, atau ForEach/Parallel lain.
- Thread berjalan sungguhan bersamaan, jadi hati-hati dengan aksi yang menyentuh file atau sumber yang sama: dua jalur yang menulis ke file yang sama bisa saling menimpa atau tercampur. Pakai path berbeda per jalur/item (misalnya sisipkan nama item dengan `{{prev.output}}`), atau atur `concurrency` ke 1.

## Secret & Variable Global

Dikelola dari menu **Secret** (ikon kunci) di sidebar aplikasi, terpisah dari workflow manapun. Sekali didaftarkan, dipanggil dari workflow mana saja lewat `{{var.NAMA}}` — tidak perlu ditulis ulang tiap workflow, dan otomatis memakai nilai terbaru tiap kali workflow dijalankan.

### Menyisipkan variable di editor

Tidak perlu mengetik `{{var.NAMA}}` sendiri. Di isian yang mendukung variable, klik tombol `{ }` atau ketik `{{`, lalu pilih dari daftar (panah atas/bawah, lalu Tab atau Enter; Esc untuk menutup). Kurung yang sudah diketik tidak digandakan. Variable baru bisa dibuat langsung dari daftar itu.

Editor juga memasangkan `()`, `[]`, `{}`, `""`, dan `''` otomatis: teks terpilih ikut dibungkus, Backspace menghapus pasangan kosong, dan Tab melompati penutup.

Dua jenis:

- **Plaintext** — nilai tersimpan apa adanya, boleh dilihat dan diedit kembali lewat UI. Cocok untuk nilai yang bukan rahasia, misalnya chat ID bot Telegram atau nama folder.
- **Secret** — nilai tersimpan di penyimpanan kredensial bawaan OS (Keychain di macOS, Credential Manager di Windows, Secret Service di Linux), **bukan** di file workflow maupun `variables.json`. Hanya bisa **diperbarui** (timpa dengan nilai baru) atau **dihapus** lewat UI — tidak pernah bisa ditampilkan lagi setelah disimpan, bahkan oleh Flow12 sendiri. Cocok untuk password, API key, token, dan sejenisnya.

Mengekspor workflow yang memakai `{{var.API_KEY}}` hanya membawa teks template itu apa adanya — nilai sesungguhnya tidak pernah ikut, baik variable-nya plaintext maupun secret.

Nilai Secret diganti `•••` di riwayat, log langsung, `flow12d.log`, peringatan, dan jawaban MCP. Node berikutnya tetap menerima nilai asli. Batasannya:

- Hanya nilai yang didaftarkan sebagai **Secret** yang disensor. Token yang diketik langsung di node tidak dikenali.
- Nilai di bawah 4 karakter tidak disensor.
- Nilai yang sudah diubah bentuk (misalnya base64 atau dipotong) tidak dikenali.
- Catatan lama di `flow12d.log` tidak ikut disensor.

`{{var.NAMA}}` yang muncul di dalam output node sebelumnya tidak diproses, hanya yang ditulis di isian node.

Jenis variable (plaintext/secret) ditentukan sekali saat dibuat. Untuk mengganti jenis, hapus variable tersebut lalu buat ulang.

## Perilaku Trigger (`flow12d daemon`)

- Daemon memeriksa tiap 2 detik; perubahan workflow langsung berlaku. Jalankan satu daemon saja.
- **Schedule** memakai waktu lokal. Jadwal yang terlewat saat daemon mati tidak disusulkan.
- **File Watch** memantau satu folder (tanpa subfolder). Memicu setelah isi folder stabil, dengan output berupa path yang baru, berubah, atau dihapus.
- File yang sudah ada saat daemon mulai, dan perubahan selama workflow itu berjalan, **tidak** memicu. Ini mencegah workflow memicu dirinya sendiri.
- Workflow yang masih berjalan tidak dimulai lagi.

## Contoh Alur: Kompres Foto Otomatis

Contoh workflow nyata yang menggabungkan beberapa node di atas:

```
[Schedule: tiap hari jam 10 malam]
        │
        ▼
[List Files: folder ~/Downloads/foto-masuk]
        │
        ▼
[Condition: apakah ada file .zip?]
   ├─ Ya ──> [Run Shell Command: ekstrak .zip] ──┐
   └─ Tidak ────────────────────────────────────┤
                                                   ▼
                                    [Run Shell Command: compress foto]
                                                   │
                                                   ▼
                                    [Write File: pindahkan ke folder arsip]
```

## Menambah Node Baru

Kalau kamu mau berkontribusi menambah node baru:

1. Tentukan kategori node (Trigger / Action / Logic)
2. Definisikan kontrak input/output-nya dengan jelas
3. Implementasikan logic eksekusi di `core/daemon`
4. Tambahkan representasi visualnya di `apps/desktop` (React Flow node component)
5. Dokumentasikan di tabel yang sesuai pada file ini

Diskusikan dulu lewat issue sebelum mengerjakan node baru yang cukup kompleks, supaya desain kontraknya bisa direview lebih dulu.
