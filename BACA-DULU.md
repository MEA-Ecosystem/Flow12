# Flow12 — File Update: Node Baru (Append/Move/Copy/Delete File + Query JSON/CSV)

Zip ini cuma berisi file yang berubah/baru, struktur foldernya sama persis
dengan repo Flow12-main. Tinggal extract lalu timpa (replace) ke lokasi yang
sama di project aslimu.

## Daftar file

Daemon (Rust):
- `core/daemon/src/nodes.rs` — diubah, tambah fungsi append_file/move_path/copy_path/delete_path
- `core/daemon/src/query.rs` — BARU, logic node Query (JSON/CSV)
- `core/daemon/src/lib.rs` — diubah, daftarkan modul query
- `core/daemon/src/model.rs` — diubah, tambah NodeKind baru + QueryFormat enum
- `core/daemon/src/executor.rs` — diubah, dispatch ke node baru

Desktop (React):
- `apps/desktop/src/kinds.js` — diubah, definisi UI 5 node baru
- `apps/desktop/src/icons.jsx` — diubah, tambah icon filePlus/move/filterSearch
- `apps/desktop/src/Inspector.jsx` — diubah, form input tiap node baru
- `apps/desktop/src/styles.css` — diubah, style checkbox field

Dokumentasi:
- `docs/node-reference.md` — diubah, tabel & penjelasan node baru
- `CHANGELOG.md` — diubah, entri Unreleased

## Catatan penting

Build frontend (`npm run build`) sudah dicoba di sandbox ini dan SUKSES,
tidak ada error.

Build Rust (`cargo build` / `cargo test`) BELUM bisa dicoba di sandbox ini
(toolchain Rust tidak tersedia/tidak bisa diinstall di sini). Sudah direview
manual teliti (sintaks, tipe, kurung seimbang) dan logic query.rs sudah
diverifikasi lewat port ulang ke Python dengan kasus test yang sama — tapi
run `cargo build && cargo test` tetap wajib di mesinmu / CI sebelum commit.

Kalau CI merah, kirim pesan errornya ke aku, nanti dibenerin.
