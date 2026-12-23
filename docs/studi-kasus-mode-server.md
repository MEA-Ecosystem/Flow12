# Studi kasus: membangun mode server Flow12 bersama AI

Catatan pemakaian nyata, 22–23 Desember 2026. Pemilik proyek mengarahkan, AI (Claude di claude.ai) menulis kode dan menguji, sebagian lewat konektor Flow12 ke komputer pemilik.

Hasil akhirnya rilis **v0.5.0** dengan mode server (beta).

## Susunannya

```
claude.ai ──konektor MCP──> daemon Flow12 di PC
                              ├── alat workflow
                              └── alat terminal ──> VM Multipass (server uji)
```

- **PC:** Linux desktop, tempat daemon Flow12 dan konektor.
- **VM:** Ubuntu 26.04, berperan sebagai server tanpa layar.
- **Lingkungan kerja AI:** sandbox terpisah untuk menulis kode dan menjalankan tes Rust.

## Alurnya

1. **Cek awal.** AI membuat workflow tiap 1 menit lewat konektor. Workflow tersimpan nonaktif dan baru diaktifkan setelah pemilik setuju. Dari sini ketahuan ada peringatan keliru soal `catch_up`.
2. **Rencana.** Pemilik bertanya apakah Flow12 bisa jalan di server. AI membaca kode, menemukan penghambatnya (terutama secret yang bergantung pada keyring), lalu mengusulkan rencana. Pemilik menyetujui.
3. **Kode.** AI menulis secret berbasis file, perintah CLI, skrip pasang, dan job rilis. Hasilnya dikirim sebagai zip, lalu pemilik menimpa dan push.
4. **Build.** GitHub Actions membuat binary, pemilik mengunduhnya.
5. **Uji di VM.** Lewat terminal Flow12, AI mengirim binary ke VM, memasang, dan menguji.
6. **Rilis.** Pemilik menaikkan versi dan merilis lewat GitHub Actions.

## Yang diuji di VM

| Uji | Hasil |
|---|---|
| Pemasangan dan pembaruan lewat `install-server.sh` | berhasil |
| Secret tanpa keyring | tersimpan dengan izin `600` |
| Jadwal tiap menit | berhasil |
| VM mati sekitar 3 menit lalu menyala | daemon menyala sendiri, jadwal terlewat disusul |
| Workflow: perintah shell memakai secret, lalu HTTP | berhasil |
| Konektor claude.ai ke VM lewat quick tunnel | berhasil |
| `cloudflared install` dan `tunnel on/off` dari CLI | berhasil |
| Pemasangan dari rilis v0.5.0 di VM baru Ubuntu 22.04 | berhasil |

Semua secret yang dipakai adalah nilai palsu.

## Bagian yang dikerjakan manusia

| Pekerjaan | Kenapa |
|---|---|
| Menyetujui rencana dan aktivasi workflow | keputusan pemilik |
| Push, menjalankan Actions, merilis | dalam sesi ini AI tidak mengakses akun GitHub untuk menulis |
| Memasang Multipass dan membuat VM | perlu `sudo` di PC |
| Menambah, menghapus, dan memasang ulang konektor | pengaturan akun claude.ai |
| Mengambil token dan menempelkannya ke konektor | token tidak boleh masuk chat |

## Batas keamanan yang sebenarnya

Tidak semua batas di atas dipaksakan oleh sistem.

- **Terminal AI berjalan dengan hak akses user.** Alat ini hanya ada kalau diizinkan di Flow12, tetapi setelah aktif, AI bisa menjalankan perintah apa pun yang bisa dijalankan user.
- **Token tidak terbaca karena disengaja.** AI menyaring output dan tidak menjalankan `remote token`. Secara teknis AI bisa melakukannya.
- **Persetujuan workflow bisa dilewati lewat terminal.** Perintah CLI `enable` dianggap persetujuan user.
- **Secret di server tidak terenkripsi.** Proses yang berjalan sebagai user `flow12` bisa membacanya.

Saran: nyalakan terminal AI hanya saat dibutuhkan, dan biarkan mati di server.

## Yang meleset

- Perintah `multipass` menggantung di terminal AI. Solusinya dijalankan di latar belakang dengan output ke file.
- Perintah panjang terpotong batas waktu sekitar 90 detik untuk akses jarak jauh.
- AI sempat mulai build di PC padahal binary dari GitHub sudah tersedia.
- AI sempat keliru menyebut URL konektor mengandung rahasia. Rahasianya ada di token.
- Tes pertama workflow aksi gagal karena AI menulis `Get`, seharusnya `GET`.
- Konektor hanya bisa satu di paket claude.ai yang dipakai, jadi konektor PC harus dilepas saat menguji konektor VM.

## Belum diuji

- VPS sungguhan.
- Binary ARM64 di mesin ARM.
