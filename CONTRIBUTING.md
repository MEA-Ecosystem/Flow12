# Berkontribusi ke Flow12

Terima kasih sudah tertarik berkontribusi! Dokumen ini menjelaskan cara setup environment development dan alur pengajuan perubahan.

## Sebelum Mulai

- Baca [docs/architecture.md](docs/architecture.md) dulu untuk paham kenapa proyek ini dipisah jadi `apps/desktop` (UI) dan `core/daemon` (background process).
- Cek [docs/roadmap.md](docs/roadmap.md) untuk tahu arah pengembangan saat ini, supaya kontribusi kamu searah dengan rencana proyek.
- Untuk perubahan besar (fitur baru, perubahan arsitektur), buka **issue diskusi dulu** sebelum mulai coding. Ini menghindari kerja yang sia-sia kalau arahnya ternyata beda.

## Prasyarat

| Tool | Kegunaan |
|---|---|
| [Rust](https://rustup.rs/) (stable) | Daemon (`core/daemon`) dan Tauri shell |
| [Node.js](https://nodejs.org/) (LTS) + pnpm | UI React (`apps/desktop`) |
| [Tauri CLI prerequisites](https://tauri.app/start/prerequisites/) | Dependency native per-OS (WebView2 di Windows, dst) |

## Setup Development

```bash
# Clone repo
git clone https://github.com/evanalmunawar/Flow12.git
cd Flow12

# Install dependency UI
cd apps/desktop
pnpm install

# Jalankan dalam mode development (hot-reload UI + build daemon otomatis)
pnpm tauri dev
```

Daemon (`flow12d`) akan otomatis ter-build dan berjalan sebagai proses terpisah saat UI dijalankan dalam mode dev.

## Struktur Branch & Commit

- Branch utama: `main` — selalu dalam kondisi stabil/bisa di-build
- Branch fitur: `feature/nama-fitur`, branch bugfix: `fix/nama-bug`
- Commit message: gunakan format singkat dan jelas, awali dengan tipe perubahan, misal:
  - `feat: tambah node Transform JS`
  - `fix: daemon gagal reconnect setelah sleep`
  - `docs: perbaiki typo di architecture.md`

## Mengajukan Pull Request

1. Fork repo, buat branch dari `main`
2. Pastikan kode lolos test & lint lokal sebelum push (lihat `scripts/`)
3. Buka PR ke `main`, isi template PR yang tersedia (jelaskan apa yang berubah dan kenapa)
4. Tunggu review — untuk perubahan yang menyentuh `core/daemon` (eksekusi shell command, filesystem access), review akan lebih ketat karena menyangkut keamanan pengguna

## Menambah Node Baru

Kalau kontribusi kamu berupa node baru untuk workflow (misal: node integrasi baru), ikuti panduan di [docs/node-reference.md](docs/node-reference.md) bagian "Menambah Node Baru" agar konsisten dengan node yang sudah ada.

## Laporan Bug & Permintaan Fitur

Gunakan template yang tersedia di [.github/ISSUE_TEMPLATE/](.github/ISSUE_TEMPLATE/). Sertakan informasi sebanyak mungkin (OS, versi Flow12, langkah reproduksi) supaya mudah ditelusuri.

## Kode Etik

Semua kontributor diharapkan mengikuti [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
