# Flow12 di server (beta)

Daemon saja, tanpa aplikasi desktop.

## Kompatibilitas

- **Ubuntu 22.04+** atau **Debian 12+**, dengan systemd
- Prosesor **x86_64** atau **ARM64** (aarch64)

Belum didukung: Ubuntu 20.04 / Debian 11 ke bawah, dan distro tanpa `apt` (AlmaLinux, Rocky, RHEL, Amazon Linux).

## Pasang

```bash
curl -fsSLO https://raw.githubusercontent.com/MEA-Ecosystem/Flow12/main/install-server.sh
sudo bash install-server.sh
```

Sebelum ada rilis yang menyertakan binary daemon, build sendiri di server:

```bash
sudo apt install build-essential pkg-config libdbus-1-dev
# pasang Rust lewat rustup, lalu di folder repo:
cargo build --release -p flow12d
sudo bash install-server.sh target/release/flow12d
```

## Pakai

Selalu lewat `sudo flow12`, supaya datanya milik user `flow12`.

```bash
sudo flow12 var set TOKEN --secret     # ketik nilainya lalu Enter
sudo flow12 import /tmp/workflow.json  # file harus bisa dibaca user flow12
sudo flow12 enable <id>
sudo flow12 history
journalctl -u flow12d
```

## Akses jarak jauh (quick tunnel)

```bash
sudo flow12 remote cloudflared install
sudo flow12 remote enable
sudo flow12 remote tunnel on
sudo flow12 remote allow <id>
sudo flow12 remote status   # URL konektor
sudo flow12 remote token    # kunci API; jangan ditempel di chat
```

Selesai: `sudo flow12 remote disable`. Pilihan lain: `sudo flow12 remote help`.

## Keamanan

Secret disimpan tanpa enkripsi di `/var/lib/flow12/.local/share/flow12/secrets.json` (izin 0600). Workflow shell dan terminal AI berjalan sebagai user yang sama sehingga bisa membacanya. Biarkan Terminal untuk AI mati.
