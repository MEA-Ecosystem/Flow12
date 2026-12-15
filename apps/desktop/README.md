# apps/desktop

Aplikasi UI Flow12 — dibangun dengan **Tauri + React**.

## Tanggung Jawab

- Kanvas drag-and-drop untuk menyusun workflow (pakai [React Flow](https://reactflow.dev/))
- Menyimpan workflow ke file JSON, dan meminta daemon menjalankannya lewat IPC (Tauri command)
- Menampilkan status eksekusi per node secara langsung (tab Langsung) dan riwayat eksekusi
- Menyalakan dan menghentikan daemon
- Contoh workflow, pratinjau cron, serta impor dan ekspor file `.json`
- Tray icon untuk kontrol cepat (belum ada)

UI ini **tidak pernah mengeksekusi node action secara langsung** (tidak akses filesystem/shell command sendiri). Semua eksekusi diteruskan ke daemon. Lihat [docs/architecture.md](../../docs/architecture.md) untuk penjelasan lengkap.

## Struktur

```
apps/desktop/
├── src/              ← Source React (App, Inspector, StepNode, konversi workflow)
├── src-tauri/        ← Rust shell Tauri (command bridge ke daemon, konfigurasi native)
└── README.md         ← file ini
```

## Menjalankan dalam Mode Development

Lihat panduan lengkap di [CONTRIBUTING.md](../../CONTRIBUTING.md).

```bash
pnpm install
pnpm tauri dev
```

## Build Production

```bash
pnpm tauri build
```

Hasil build akan ada di `src-tauri/target/release/bundle/`.

## Tanpa Tauri

`pnpm dev` di browser biasa memakai backend tiruan di memori (`src/mockBackend.js`), berguna untuk mengerjakan tampilan saja. Daemon dan eksekusi sungguhan hanya ada di dalam aplikasi Tauri.
