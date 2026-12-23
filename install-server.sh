#!/usr/bin/env bash
# Memasang atau memperbarui daemon Flow12 di server Linux
# (Ubuntu 22.04+ atau Debian 12+, x86_64 atau ARM64, systemd).
#   sudo bash install-server.sh                  # unduh dari rilis terbaru
#   sudo bash install-server.sh /path/ke/flow12d # pakai binary buatan sendiri
set -euo pipefail

REPO="MEA-Ecosystem/Flow12"
PENGGUNA="flow12"
RUMAH="/var/lib/flow12"
gagal() { echo "Flow12: $*" >&2; exit 1; }

# Semuanya di dalam fungsi, supaya unduhan yang terputus tidak menjalankan separuh skrip.
utama() {
  [ "$(id -u)" = "0" ] || gagal "jalankan dengan sudo."
  case "$(uname -m)" in
    x86_64) arsitektur="x86_64" ;;
    aarch64 | arm64) arsitektur="aarch64" ;;
    *) gagal "arsitektur $(uname -m) belum didukung (hanya x86_64 dan ARM64)." ;;
  esac
  ASET="flow12d-linux-$arsitektur.tar.gz"
  command -v apt-get >/dev/null || gagal "butuh apt (Debian atau Ubuntu)."
  command -v systemctl >/dev/null || gagal "butuh systemd."

  apt-get update -qq
  apt-get install -y -qq ca-certificates curl libdbus-1-3 >/dev/null

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  if [ -n "${1:-}" ]; then
    [ -f "$1" ] || gagal "file $1 tidak ada."
    cp "$1" "$tmp/flow12d"
  else
    dasar="https://github.com/$REPO/releases/latest/download"
    curl -fsSL "$dasar/$ASET" -o "$tmp/$ASET" || gagal "rilis terbaru belum menyertakan $ASET."
    curl -fsSL "$dasar/$ASET.sha256" -o "$tmp/$ASET.sha256" || gagal "checksum tidak bisa diunduh."
    (cd "$tmp" && sha256sum -c --quiet "$ASET.sha256") || gagal "checksum tidak cocok."
    tar -xzf "$tmp/$ASET" -C "$tmp"
  fi

  id "$PENGGUNA" >/dev/null 2>&1 \
    || useradd --system --create-home --home-dir "$RUMAH" --shell /bin/bash "$PENGGUNA"
  chmod 700 "$RUMAH"
  install -m 755 "$tmp/flow12d" /usr/local/bin/flow12d

  # Perintah `flow12` selalu bekerja di data milik user flow12, bukan milik root.
  cat > /usr/local/bin/flow12 <<WRAP
#!/bin/sh
exec runuser -u $PENGGUNA -- env FLOW12_CLI="sudo flow12" HOME=$RUMAH XDG_DATA_HOME=$RUMAH/.local/share /usr/local/bin/flow12d "\$@"
WRAP
  chmod 755 /usr/local/bin/flow12

  runuser -u "$PENGGUNA" -- mkdir -p "$RUMAH/.local/share/flow12"
  # Ditolak kalau sudah ada secret di keyring; di server baru tidak mungkin terjadi.
  /usr/local/bin/flow12 secrets use-file

  cat > /etc/systemd/system/flow12d.service <<UNIT
[Unit]
Description=Flow12 daemon
After=network-online.target
Wants=network-online.target

[Service]
User=$PENGGUNA
Environment=HOME=$RUMAH XDG_DATA_HOME=$RUMAH/.local/share
WorkingDirectory=$RUMAH
ExecStart=/usr/local/bin/flow12d daemon
Restart=on-failure
RestartSec=5
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
UNIT

  systemctl daemon-reload
  systemctl enable flow12d >/dev/null
  systemctl restart flow12d
  echo "Selesai. Cek: systemctl status flow12d. Perintah: sudo flow12 var list"
}

utama "$@"
