<div align="center">

<img src="assets/icon/icon.svg" width="120" height="120" alt="Flow12 logo" />

# Flow12

**Automasi workflow visual yang jalan 100% di perangkatmu sendiri — tanpa server, tanpa cloud.**

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue.svg)](LICENSE)
[![Build Status](https://img.shields.io/github/actions/workflow/status/mea-ecosystem/flow12/build.yml?branch=main)](.github/workflows/build.yml)
[![Latest Release](https://img.shields.io/github/v/release/mea-ecosystem/flow12)](https://github.com/mea-ecosystem/flow12/releases/latest)

[**⬇ Unduh Flow12**](https://github.com/mea-ecosystem/flow12/releases/latest) · [Dokumentasi](docs/README.md) · [Laporkan Bug](.github/ISSUE_TEMPLATE/bug_report.md) · [Roadmap](docs/roadmap.md)

</div>

---

## Apa itu Flow12?

Flow12 adalah aplikasi desktop untuk membuat automasi dengan cara **drag-and-drop** — mirip n8n atau Zapier, tapi dengan satu perbedaan mendasar: **tidak butuh server sama sekali**. Semua workflow berjalan secara lokal di komputermu sendiri, lewat proses background (*daemon*) yang ringan dan tetap aktif walau aplikasi ditutup.

Cocok untuk kamu yang:
- Males nulis script berulang buat tugas rutin (pindah file, convert, backup, dsb)
- Nggak mau bayar/hosting server automasi cloud
- Mau automasi yang bisa dijadwalkan (cron) atau dipicu perubahan file, tanpa expose apa pun ke jaringan luar

### Contoh kasus nyata

> "Setiap folder `Downloads` ada foto baru → cek kalau ada `.zip`, ekstrak dulu → compress semua foto → pindahkan ke folder arsip."

Flow yang biasanya butuh script custom, sekarang disusun lewat node yang tinggal disambung-sambung di kanvas.

---

## Status

Masih tahap awal (versi 0.1). Daemon sudah lengkap (semua node, jadwal cron, pantau file, log), dan aplikasi desktop versi pertama sudah ada: kanvas drag-and-drop, jalankan workflow, riwayat eksekusi. Daemon bisa diatur menyala saat login. Ada ikon tray. Belum ada log real-time, maupun installer rilis resmi.

**Mencoba installer dari CI:** buka tab *Actions* di GitHub, pilih run terbaru, lalu unduh dari bagian *Artifacts* (`.deb` untuk Linux, `.exe` untuk Windows, `.dmg` untuk macOS). Installer belum ditandatangani, jadi Windows (SmartScreen) dan macOS (Gatekeeper) akan memberi peringatan.

Baru mulai? Baca [panduan memulai](docs/getting-started.md).

## Mencoba Daemon

```bash
cargo run -p flow12d -- new "Coba"     # buat workflow, mencetak ID
cargo run -p flow12d -- run <id>       # jalankan sekali
cargo run -p flow12d -- daemon         # jalankan jadwal & pantau file

cd apps/desktop && pnpm install && pnpm tauri dev   # aplikasi desktop
```

## Fitur Utama (target v1)

- 🖱️ **Kanvas drag-and-drop** — susun workflow tanpa nulis kode berulang
- 🔄 **Jalan di background** — daemon terpisah, tetap aktif walau window ditutup
- ⏰ **Trigger fleksibel** — manual, jadwal (cron), atau pantau perubahan file/folder
- 🧩 **Node dasar siap pakai** — HTTP Request, Run Shell Command, Baca/Tulis File, Transform (JS), Condition
- 📜 **Log eksekusi jelas** — tau persis kapan workflow jalan, berhasil, atau gagal
- 🗂️ **Workflow tersimpan sebagai file lokal** — gampang di-backup, di-share, atau di-commit ke git

Lihat rencana fitur selanjutnya (termasuk integrasi AI agent via MCP) di [docs/roadmap.md](docs/roadmap.md).

---

## Unduh

> Belum ada rilis. Tabel ini rencana format installer setelah aplikasi desktop selesai.

| Platform | Unduhan |
|---|---|
| Windows | [Flow12-Setup.exe](https://github.com/mea-ecosystem/flow12/releases/latest) |
| macOS | [Flow12.dmg](https://github.com/mea-ecosystem/flow12/releases/latest) |
| Linux | [Flow12.AppImage](https://github.com/mea-ecosystem/flow12/releases/latest) / [.deb](https://github.com/mea-ecosystem/flow12/releases/latest) |

> Semua installer dibuat otomatis lewat GitHub Actions setiap rilis baru. Lihat [semua rilis](https://github.com/mea-ecosystem/flow12/releases).

---

## Peta Repo

```
flow12/
├── apps/desktop/     → Aplikasi UI (Tauri + React) — kanvas, editor workflow
├── core/daemon/       → flow12d, proses background (Rust) — scheduler & eksekusi workflow
├── docs/              → Seluruh dokumentasi proyek
├── assets/            → Logo, ikon, screenshot
└── .github/           → CI/CD (build & release otomatis), template issue/PR
```

Detail arsitektur lengkap ada di [docs/architecture.md](docs/architecture.md).

---

## Ikut Berkontribusi

Flow12 masih di tahap awal pengembangan dan terbuka untuk kontribusi dalam bentuk apa pun — kode, laporan bug, ide fitur, atau perbaikan dokumentasi.

Baca [CONTRIBUTING.md](CONTRIBUTING.md) untuk panduan setup development dan alur pull request.

## Lisensi

Flow12 dirilis di bawah lisensi [Apache 2.0](LICENSE).
