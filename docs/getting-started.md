# Memulai dengan Flow12

Panduan singkat memakai aplikasi desktop Flow12. Aplikasi juga menampilkan versi ringkas panduan ini di halaman awal (tombol **Contoh & cara pakai**).

## Percobaan pertama (2 menit)

1. Buka Flow12. Di halaman awal, klik contoh **Halo Flow12**.
2. Klik **Jalankan**.
3. Buka tab **Riwayat** di kanan. Node yang berhasil berbingkai hijau di kanvas.
4. Cek folder home-mu: ada file `flow12-halo.txt`.

## Cara kerja

Workflow adalah rangkaian **node** yang dijalankan berurutan. Output satu node menjadi input node berikutnya, dan bisa dipakai di isian node lewat `{{prev.output}}`.

| Ingin melakukan | Pakai node |
|---|---|
| Menjalankan program | Jalankan program |
| Membaca, menulis, atau mendaftar file | Baca file, Tulis file, Daftar file |
| Memanggil web atau API | Permintaan HTTP |
| Memilih jalur berdasarkan isi data | Kondisi (cabang ya/tidak) |
| Mengolah teks atau JSON | Olah data (JavaScript) |

Node pertama selalu **pemicu**. Ubah jenisnya lewat panel Properti:

- **Manual**: berjalan saat kamu menekan Jalankan.
- **Jadwal**: berjalan otomatis sesuai cron. Pilih dari contoh jadwal, dan pratinjau waktu jalan berikutnya akan muncul.
- **Pantau folder**: berjalan saat ada file baru, berubah, atau terhapus di sebuah folder.

Jadwal dan pantau folder hanya berjalan kalau workflow **Aktif** dan **Daemon aktif** (kiri bawah). Daemon menyala otomatis saat aplikasi dibuka dan tetap hidup setelah jendela ditutup.

## Menyimpan, ekspor, dan impor

- Perubahan baru tersimpan setelah menekan **Simpan** (atau saat menekan Jalankan atau Ekspor). Pindah ke workflow lain saat ada perubahan belum tersimpan akan meminta klik sekali lagi.
- **Ekspor** menyimpan salinan workflow sebagai file `.json`, untuk cadangan atau dibagikan.
- **Impor** (di atas daftar workflow) membaca file `.json` sebagai workflow baru. Workflow tidak pernah menimpa yang sudah ada.
- **Hasil impor selalu nonaktif.** Workflow dari orang lain bisa menjalankan program dan menulis file di komputermu. Periksa node-nya, terutama Jalankan program dan Tulis file, sebelum mengaktifkan.

## Kalau ada yang tidak jalan

- **Jadwal tidak pernah jalan**: cek pratinjau cron di panel Properti, pastikan workflow Aktif dan Daemon aktif.
- **Node berbingkai merah**: buka tab Riwayat, pesan errornya tertulis di bawah nama node.
- **Sambungan ditolak**: alur tidak boleh berputar kembali ke node sebelumnya.

Detail tiap node ada di [node-reference.md](node-reference.md).

## Menyala otomatis saat login

Buka **Pengaturan**, lalu centang **Nyalakan daemon dan ikon tray saat login**. Jadwal dan pantau folder akan berjalan tanpa perlu membuka aplikasi. Matikan centang ini sebelum menghapus aplikasi.

## Menghubungkan asisten AI (MCP)

Aplikasi AI yang mendukung server MCP lokal (misalnya Claude Desktop) bisa melihat dan menjalankan workflow-mu.

1. Buka **Pengaturan** lalu klik **Salin konfigurasi MCP**.
2. Di Claude Desktop: **Settings → Developer → Edit Config**. Tempel konfigurasinya. Kalau file itu sudah punya `mcpServers`, cukup tambahkan bagian `flow12` di dalamnya.
3. Tutup Claude Desktop sepenuhnya, buka lagi, lalu minta misalnya: "tampilkan workflow Flow12-ku".

Hanya workflow **aktif** yang bisa dijalankan AI. Output workflow yang dijalankan ikut terkirim ke layanan AI tersebut, jadi perhatikan kalau isinya rahasia.

### AI berbasis web (claude.ai dan sejenisnya)

AI berbasis web menghubungi server dari cloud-nya, bukan dari komputermu, jadi Flow12 perlu terjangkau dari internet. Fitur ini mati secara bawaan. Tunnel-nya bisa dipasang dan dinyalakan dari Flow12, atau memakai tunnel buatanmu sendiri.

1. Buka **Pengaturan**, bagian **MCP jarak jauh**, lalu centang **Aktifkan MCP jarak jauh**. Token dibuat otomatis.
2. Centang hanya workflow yang boleh dipakai AI. Daftar kosong berarti tidak ada yang bisa diakses.
3. Di bagian **Tunnel (cloudflared)** klik **Pasang cloudflared**, baca rencananya, lalu setujui. Flow12 mengunduh dari rilis resmi Cloudflare dan memeriksa hash-nya. Setelah terpasang klik **Nyalakan tunnel** dan setujui penjelasannya. Daemon menjalankan tunnel, lalu **Host publik** dan **URL konektor** terisi sendiri dalam beberapa detik. (Tunnel buatanmu sendiri, seperti Tailscale Funnel atau Cloudflare Tunnel bernama, juga bisa: jangan nyalakan tunnel Flow12, cukup isi Host publik.)
4. Di AI, tambahkan konektor kustom dengan URL tersebut dan header `Authorization: Bearer <token>` (tombol **Salin** di samping token).

Status berubah menjadi **Berjalan** begitu daemon menyala; daemon menyesuaikan diri tiap beberapa detik. Alamat tunnel tanpa akun berganti setiap tunnel dinyalakan ulang (**Nyalakan ulang**, daemon dimulai ulang, atau komputer dinyalakan lagi), jadi konektor di AI harus diedit dengan URL yang baru. **Buat ulang** token mematikan token lama, jadi konektor di AI harus dihapus lalu ditambah ulang. Pengaturan yang sama tersedia lewat terminal: `flow12d remote help`.

Siapa pun yang memegang URL dan token bisa menjalankan workflow yang kamu centang di komputermu. Jangan bagikan token, dan centang seperlunya.

## Peringatan saat workflow gagal

Buka **Pengaturan** (ikon roda gigi di sisi kiri), lalu pilih **Diam**, **Notifikasi saja**, atau **Alarm + notifikasi**. Alarm berbunyi sampai dimatikan atau sampai batas menitnya. Tekan **Tes peringatan** untuk mencoba. Peringatan hanya untuk jadwal dan pantau file; run manual hasilnya sudah terlihat di layar.

**Server tanpa layar:** notifikasi tidak akan terlihat dan alarm butuh speaker. Isi **Perintah tambahan**, yang menerima `FLOW12_WORKFLOW` dan `FLOW12_ERROR`. Contoh (Linux/macOS, ganti topiknya):

```bash
curl -d "$FLOW12_WORKFLOW: $FLOW12_ERROR" https://ntfy.sh/topik-rahasiamu
```

Layanan luar akan menerima pesan error itu. Tanpa UI, atur lewat `alerts.json` di folder data:

```json
{ "mode": "off", "alarm_minutes": 5, "command": "..." }
```

`flow12d alarm test` mencoba peringatan, `flow12d alarm off` mematikan alarm. Di Linux, notifikasi butuh `notify-send` dan alarm butuh `paplay` atau `aplay`.

## Ikon tray

Ikon ini opsional dan bisa dimatikan lewat **Tampilkan ikon tray** di Pengaturan. Panduan memunculkannya ada di menu **Tentang**.

Selama aplikasi berjalan ada ikon Flow12 di tray. Titik hijau berarti daemon aktif, merah berarti mati. Dari menunya kamu bisa memulai atau menghentikan daemon, menjalankan workflow, dan mematikan alarm.

Opsi **Nyalakan daemon dan ikon tray saat login** memunculkan ikonnya tanpa membuka jendela. Sesi yang dimulai dari login selalu tetap di tray saat jendelanya ditutup; pilih **Keluar** di menu tray untuk menutup aplikasi.

Supaya ikonnya tetap ada setelah jendela ditutup pada sesi biasa, nyalakan **Tetap di tray saat jendela ditutup** di Pengaturan. Di Linux butuh dukungan AppIndicator (di GNOME polos perlu ekstensi); cek ikonnya muncul dulu sebelum menyalakan opsi itu. Kalau jendelanya tersembunyi, membuka Flow12 lagi akan memunculkannya.
