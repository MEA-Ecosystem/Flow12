# Konvensi File & Direktori Data

Flow12 menyimpan data (konfigurasi, definisi workflow, log eksekusi, file sementara) secara lokal di perangkat pengguna. Dokumen ini menjelaskan konvensi penamaan supaya struktur data tersebut **rapi, dan mudah dibersihkan secara manual tanpa risiko user salah hapus file penting**.

## Lokasi Data

Semua data Flow12 disimpan di satu folder root per-user:

| OS | Lokasi |
|---|---|
| Linux | `~/.local/share/flow12/` |
| macOS | `~/Library/Application Support/flow12/` |
| Windows | `%APPDATA%\flow12\data\` |

Folder ini diawali titik (atau berada di lokasi data aplikasi standar OS) secara sengaja — ini menandakan **"folder internal aplikasi, jangan diutak-atik manual kecuali tahu apa yang dilakukan."**

## File Ekspor

Workflow yang diekspor dari UI adalah salinan persis file di `workflows/` (satu file `.json`). Saat diimpor, workflow mendapat ID baru, timestamp baru, dan status **nonaktif**. File yang rusak, terlalu besar (lebih dari 5 MB), atau berisi alur berputar ditolak.

## Struktur di Dalamnya

> Saat ini yang sudah dibuat hanya `workflows/`, `logs/flow12d.log` (satu baris JSON per eksekusi), dan `flow12d.sock` (socket IPC, hanya di Linux/macOS). `config.toml`, `tmp/`, rotasi, dan pembersihan otomatis masih rencana.

```
flow12/
├── workflows/           ← definisi workflow (.json), JANGAN hapus manual
├── variables.json       ← daftar variable/Secret (nama saja utk secret), JANGAN hapus manual
├── config.toml          ← konfigurasi daemon, JANGAN hapus manual
├── logs/
│   ├── flow12d.log            ← log aktif, aman dibaca kapan saja
│   └── archive/
│       └── 2026-11.log.gz     ← log lama terkompresi, aman dihapus manual
└── tmp/
    ├── ~exec_8f2a.tmp         ← file kerja sementara saat eksekusi node berjalan
    └── temp_download_x1.tmp   ← contoh file sementara hasil node HTTP/download
```

## Aturan Penamaan (Konvensi Simbol)

Supaya user bisa membedakan sekilas file mana yang **aman dihapus manual** dan mana yang **penting/jangan disentuh**, Flow12 mengikuti aturan berikut secara konsisten:

| Pola | Artinya | Aman dihapus manual? |
|---|---|---|
| **Diawali titik** (`.flow12/`, file tersembunyi) | Data internal aplikasi (state, config) | ❌ Tidak — bisa merusak state aplikasi |
| **Diawali `~`** (contoh: `~exec_8f2a.tmp`) | File kerja sementara yang sedang aktif dipakai proses berjalan | ⚠️ Sebaiknya tidak saat daemon jalan, tapi tidak fatal — daemon akan regenerasi saat butuh |
| **Ekstensi `.tmp`** | File sementara, sudah tidak dipakai lagi setelah proses selesai | ✅ Ya, aman dihapus kapan saja |
| **Ekstensi `.log`** | Log eksekusi, murni informasi, tidak memengaruhi fungsi aplikasi | ✅ Ya, aman dihapus kapan saja |
| **Folder `logs/archive/`** | Log lama yang sudah dikompresi otomatis oleh daemon | ✅ Ya, aman dihapus seluruhnya |

**Aturan simpelnya untuk user:** *"Kalau nama filenya `.tmp` atau `.log`, atau ada di dalam folder `logs/`, aman dihapus. Selain itu, biarkan saja."*

## Pembersihan Otomatis

Daemon melakukan housekeeping otomatis secara berkala:

- File di `tmp/` yang lebih tua dari 24 jam dan tidak sedang dipakai proses aktif akan dihapus otomatis
- Log di `logs/flow12d.log` akan di-rotate dan diarsipkan (dikompresi) setiap bulan ke `logs/archive/`
- Arsip log yang lebih lama dari 90 hari akan dihapus otomatis (threshold ini akan dibuat configurable di `config.toml`)

Pembersihan manual oleh user tetap didukung sepenuhnya — konvensi di atas memastikan user bisa melakukannya dengan percaya diri tanpa perlu takut merusak aplikasi.
