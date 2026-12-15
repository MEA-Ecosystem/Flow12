# Referensi Node

Daftar node bawaan Flow12 beserta kegunaannya. Dokumen ini akan terus bertambah seiring node baru ditambahkan.

## Trigger Node

Node yang memulai eksekusi sebuah workflow. Setiap workflow harus diawali dengan tepat satu trigger node.

| Node | Deskripsi |
|---|---|
| **Manual** | Workflow hanya berjalan ketika user menekan tombol "Run" di UI |
| **Schedule** | Workflow berjalan otomatis sesuai jadwal cron (misal: setiap hari jam 7 pagi) |
| **File Watch** | Workflow berjalan ketika ada perubahan (file baru/diubah/dihapus) di folder yang dipantau |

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

## Logic Node

| Node | Deskripsi |
|---|---|
| **Condition** | Mengevaluasi kondisi (if/else) berdasarkan output node sebelumnya, menentukan cabang mana yang dijalankan selanjutnya |
| **Transform** | Mengolah data memakai expression JavaScript atau skrip Python kecil (misal: mengubah format JSON hasil HTTP Request) |

## Perilaku Node

- Tiap node bisa diulang saat gagal (`retries`, maksimal 10, jeda 2, 4, 6 detik dan seterusnya). Hati-hati untuk aksi yang tidak aman diulang, misalnya kirim data lewat POST.
- Node berjalan berurutan. Kalau satu node gagal, eksekusi berhenti.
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
