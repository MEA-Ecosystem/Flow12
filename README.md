<div align="center">

<img src="assets/icon/icon.svg" width="120" height="120" alt="Flow12 logo" />

# Flow12

**Automasi workflow visual yang jalan 100% di perangkatmu sendiri — tanpa server, tanpa cloud.**

**Bahasa Indonesia** · [English](#english)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue.svg)](LICENSE)
[![Build Status](https://img.shields.io/github/actions/workflow/status/MEA-Ecosystem/Flow12/build.yml?branch=main)](.github/workflows/build.yml)
[![Latest Release](https://img.shields.io/github/v/release/MEA-Ecosystem/Flow12)](https://github.com/MEA-Ecosystem/Flow12/releases/latest)

[**⬇ Unduh Flow12**](https://github.com/MEA-Ecosystem/Flow12/releases/latest) · [Dokumentasi](docs/README.md) · [Laporkan Bug](.github/ISSUE_TEMPLATE/bug_report.md) · [Roadmap](docs/roadmap.md)

</div>

---

<p align="center">
  <img src="assets/screenshots/editor.png" alt="Editor workflow Flow12: kanvas node dan hasil eksekusi" width="100%" />
</p>
<p align="center">
  <img src="assets/screenshots/beranda.png" alt="Beranda Flow12" width="49%" />
  <img src="assets/screenshots/contoh.png" alt="Contoh workflow siap pakai" width="49%" />
</p>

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

Masih tahap awal (seri 0.x). Daemon dan aplikasi desktop sudah jalan: kanvas drag-and-drop, jadwal cron, pantau file, riwayat eksekusi, peringatan saat gagal, ikon tray, nyala otomatis saat login, dan log eksekusi langsung (node berputar saat berjalan, langkah muncul seketika).

Installer ada di halaman [Releases](https://github.com/MEA-Ecosystem/Flow12/releases). Kalau halaman itu masih kosong, ambil dari tab *Actions*: pilih run **Build & Test** terbaru, lalu unduh dari bagian *Artifacts*. Installer belum ditandatangani, jadi Windows (SmartScreen) dan macOS (Gatekeeper) akan memberi peringatan.

Baru mulai? Baca [panduan memulai](docs/getting-started.md).

## Mencoba Daemon

```bash
cargo run -p flow12d -- new "Coba"     # buat workflow, mencetak ID
cargo run -p flow12d -- run <id>       # jalankan sekali
cargo run -p flow12d -- daemon         # jalankan jadwal & pantau file

cd apps/desktop && pnpm install && pnpm tauri dev   # aplikasi desktop
```

## Fitur Utama

- 🖱️ **Kanvas drag-and-drop**: susun workflow tanpa nulis kode berulang
- 🔄 **Jalan di background**: daemon terpisah, tetap aktif walau jendela ditutup
- ⏰ **Pemicu fleksibel**: manual, jadwal (cron), atau pantau perubahan file/folder
- 🧩 **Node siap pakai**: HTTP Request, Shell Command, Baca/Tulis File, Transform (JS/Python), Condition, Pilih jalur, Tunggu
- 🧵 **Multi-thread**: Ulangi tiap item (beberapa item sekaligus) dan Jalankan bersamaan (beberapa jalur sekaligus)
- 🔔 **Peringatan saat gagal**: notifikasi, alarm, atau perintah sendiri (misalnya kirim ke HP)
- ⏱️ **Tahan gangguan**: coba ulang per node dan batas waktu Shell Command
- 🖥️ **Ikon tray (opsional)**: lihat status daemon dan jalankan workflow tanpa buka aplikasi
- 📜 **Riwayat eksekusi**: tahu kapan workflow jalan, berhasil, atau gagal
- 🗂️ **Workflow berupa file lokal**: gampang di-backup, dibagikan, atau di-commit ke git

Lihat rencana fitur selanjutnya (termasuk integrasi AI agent via MCP) di [docs/roadmap.md](docs/roadmap.md).

---

## Unduh

| Platform | Format installer |
|---|---|
| Windows | `.exe` |
| macOS | `.dmg` |
| Linux (Debian, Ubuntu, Zorin) | `.deb` |

Atau pasang lewat terminal (perintah yang sama dipakai untuk memperbarui):

```bash
# Linux (Debian, Ubuntu, Zorin) dan macOS
curl -fsSL https://raw.githubusercontent.com/MEA-Ecosystem/Flow12/main/install.sh | bash
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/MEA-Ecosystem/Flow12/main/install.ps1 | iex
```

Sebelum menjalankan, isinya bisa dibaca di [install.sh](install.sh) dan [install.ps1](install.ps1).

Semua installer ada di [halaman Releases](https://github.com/MEA-Ecosystem/Flow12/releases), dibuat otomatis lewat GitHub Actions setiap rilis baru.

---

## Mode Server (beta)

Daemon Flow12 juga bisa dipasang di server tanpa desktop. Kompatibel dengan **Ubuntu 22.04+** atau **Debian 12+** (x86_64 dan ARM64). Cara pasang: [docs/server.md](docs/server.md).

## Peta Repo

```
Flow12/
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

---

<a id="english"></a>

## English

[⬆ Bahasa Indonesia](#flow12)

**Flow12 is a local-first visual workflow automation app for your desktop, an open-source alternative to n8n and Zapier that needs no server and no cloud.** Drag and drop nodes on a canvas; a lightweight background daemon runs your workflows even when the window is closed. The app interface is currently in Indonesian.

### Features

- **Drag-and-drop editor** for building workflows
- **Triggers:** manual, cron schedule, or file and folder watch
- **Nodes:** HTTP Request, Shell Command, file operations, JavaScript or Python Transform, data query, Condition, Switch, and Delay
- **Multi-threading:** ForEach (process several items at once) and Parallel (run several branches at once, then join their results)
- **Failure alerts:** desktop notification, repeating alarm, or your own command
- **Reliability:** per-node retries and Shell Command timeouts
- **Tray icon (optional)** to check the daemon and run workflows
- **Run history**, and workflows stored as local JSON files you can export and import

### Install

```bash
# Linux (Debian, Ubuntu, Zorin) and macOS
curl -fsSL https://raw.githubusercontent.com/MEA-Ecosystem/Flow12/main/install.sh | bash
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/MEA-Ecosystem/Flow12/main/install.ps1 | iex
```

Or download the installer (`.deb`, `.exe`, `.dmg`) from [Releases](https://github.com/MEA-Ecosystem/Flow12/releases). Installers are not code-signed yet, so your system may show a security warning. Flow12 is still early (0.x).

### Contributing and license

See [CONTRIBUTING.md](CONTRIBUTING.md). Released under [Apache 2.0](LICENSE).
