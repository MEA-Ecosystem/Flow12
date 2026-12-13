# Flow12 — Login Akun MEA Ecosystem (MCP remote, tahap 1: auth desktop)

Zip ini berisi file yang baru/berubah untuk fitur login desktop app
lewat browser eksternal + deep link (flow12://), bagian dari rencana
besar MCP remote. Extract lalu timpa ke lokasi yang sama di project
Flow12-main kamu.

## Daftar file

Daemon (Rust):
- `core/daemon/src/auth.rs` — BARU, simpan/baca sesi token, exchange_code(), logout()
- `core/daemon/src/lib.rs` — diubah, daftarkan modul auth
- `core/daemon/src/ipc.rs` — diubah, tambah Request::AuthCallback/AuthStatus/AuthLogout
- `core/daemon/src/daemon.rs` — diubah, dispatch ke modul auth

Desktop (Tauri/Rust):
- `apps/desktop/src-tauri/src/main.rs` — diubah, command open_login/auth_status/auth_logout + listener deep link
- `apps/desktop/src-tauri/Cargo.toml` — diubah, tambah tauri-plugin-deep-link, tauri-plugin-opener, feature deep-link di single-instance
- `apps/desktop/src-tauri/tauri.conf.json` — diubah, daftarkan scheme flow12

## Yang BELUM dikerjakan (lanjutan)

- UI React (tombol "Login" di Settings.jsx yang panggil invoke('open_login'),
  dan dengar event 'flow12://login-result') — belum disentuh
- WebSocket relay ke Cloudflare Worker (daemon connect, AI assistant hit
  endpoint MCP) — ini tahap besar berikutnya setelah login beres

## Wajib dicek sebelum commit

`cargo build && cargo test` BELUM bisa dicoba di sandbox ini (toolchain
Rust tidak tersedia). Sudah direview manual teliti (sintaks, tipe, kurung
seimbang) dan setiap API Tauri yang agak rawan (terutama interaksi
tauri-plugin-deep-link dengan tauri-plugin-single-instance) sudah
diverifikasi langsung ke dokumentasi resmi docs.rs — tapi build sungguhan
di mesinmu/CI tetap WAJIB sebelum commit.

Testing custom protocol flow12:// per-platform:
- Linux: hanya terdaftar penuh ke OS setelah app di-install (.deb/
  AppImage), BUKAN pas `cargo tauri dev` saja — app.deep_link().register_all()
  di setup() menutupi ini untuk testing dev.
- macOS: terdaftar otomatis dari tauri.conf.json, tidak perlu langkah
  tambahan.
- Windows: registry key otomatis oleh installer NSIS.

Kalau CI merah atau ada error saat testing manual, kirim pesan errornya,
nanti dibenerin.
