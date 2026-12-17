# Roadmap Flow12

Status pengembangan dan rencana ke depan. Dokumen ini akan terus diperbarui seiring progres.

## v1 — MVP yang Beneran Bisa Dipakai

Target: automasi harian yang nyata (bukan sekadar demo), 100% lokal.

- [x] Daemon (`flow12d`) berjalan sebagai proses background independen (dinyalakan otomatis oleh aplikasi desktop; bisa diatur ikut menyala saat login)
- [x] Kanvas drag-and-drop (Tauri + React Flow)
- [x] Trigger: Manual, Schedule (cron), File Watch
- [x] Node dasar: HTTP Request, Run Shell Command, Read/Write File, Transform (JS), Condition
- [x] IPC antara daemon dan UI
- [x] Execution log viewer di UI
- [x] Workflow tersimpan sebagai file JSON lokal
- [x] Installer untuk Windows, macOS, Linux (lewat GitHub Actions; installer belum ditandatangani, rilis resmi pertama belum dibuat)

## v1.x — Penyempurnaan

- [x] Transform/Expression node: tambah dukungan Python (via subprocess, opsional)
- [x] Auto-start daemon saat OS boot (opsional, user-configurable)
- [x] Peringatan saat gagal (notifikasi, alarm, perintah kustom), batas waktu Shell Command, dan coba ulang per node
- [x] Node alur lanjutan: Pilih jalur (Switch), Tunggu (Delay), Ulangi tiap item (ForEach), dan Jalankan bersamaan (Parallel), dengan eksekusi multi-thread untuk jalur yang berjalan sekaligus
- [ ] Node tambahan sesuai kebutuhan komunitas (lihat issue dengan label `node-request`)
- [x] Import/export workflow sebagai file tunggal untuk sharing antar pengguna (file `.json`)

## v2 — Integrasi AI Agent (via MCP)

Flow12 bisa diekspos sebagai **MCP (Model Context Protocol) server**, sehingga AI assistant yang dipakai user bisa:

- [x] Melihat daftar workflow yang ada
- [x] Menjalankan workflow aktif atas permintaan user lewat chat, dan melihat riwayatnya
- [x] Terhubung lewat stdio (aplikasi AI di komputer yang sama)
- [x] Terhubung dari AI berbasis web lewat HTTP (opsional, mati secara bawaan, lewat tunnel buatan user dan token; diatur di Pengaturan atau `flow12d remote`)
- [ ] (Jangka panjang) Membantu menyusun workflow baru dari deskripsi bahasa natural

Catatan penting: Flow12 **tidak** menyediakan model AI sendiri. Pendekatannya adalah membuat Flow12 bisa "dipanggil" oleh AI assistant pilihan user sendiri. Lihat alasan di [decisions.md](decisions.md#5-fitur-ai-agent-v2-lewat-mcp-bukan-model-ai-bawaan).

## v3 dan Seterusnya (Belum Final)

Ide-ide yang masih dipertimbangkan, belum jadi komitmen:

- Webhook trigger (dengan opsi tunnel lokal eksplisit, tetap mempertahankan prinsip "no server wajib")
- Node marketplace/plugin eksternal buatan komunitas
- Sinkronisasi workflow antar perangkat (opsional, tetap local-first — bukan cloud wajib)

---

Punya ide fitur? Buka [issue dengan template feature request](../.github/ISSUE_TEMPLATE/feature_request.md).
