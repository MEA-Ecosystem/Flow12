#!/usr/bin/env bash
# Memasang atau memperbarui Flow12 di Linux (Debian/Ubuntu/Zorin) dan macOS.
set -euo pipefail

REPO="MEA-Ecosystem/Flow12"
gagal() { echo "Flow12: $*" >&2; exit 1; }

# Semuanya di dalam fungsi, supaya unduhan yang terputus tidak menjalankan separuh skrip.
utama() {
  case "$(uname -s)" in
    Linux)
      command -v apt >/dev/null || gagal "butuh apt (Debian, Ubuntu, Zorin, dan turunannya)."
      [ "$(dpkg --print-architecture)" = "amd64" ] || gagal "installer Linux baru tersedia untuk 64-bit (amd64)."
      pola='\.deb' ;;
    Darwin)
      if [ "$(uname -m)" = "arm64" ]; then pola='_aarch64\.dmg'; else pola='_x64\.dmg'; fi ;;
    *) gagal "sistem ini belum didukung. Di Windows pakai install.ps1." ;;
  esac

  data=$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest") \
    || gagal "tidak bisa membaca rilis terbaru (belum ada rilis, atau GitHub membatasi permintaan)."
  url=$(printf '%s' "$data" | grep -oE "https://[^\"]*$pola\"" | head -1 | tr -d '"') || true
  [ -n "$url" ] || gagal "rilis terbaru belum punya installer untuk komputer ini."
  versi=$(printf '%s' "$url" | sed -E 's|.*/download/v?([^/]+)/.*|\1|')

  if [ "$(uname -s)" = "Linux" ]; then
    terpasang=$(dpkg-query -W -f='${Version}' flow12 2>/dev/null || true)
    [ "$terpasang" != "$versi" ] || { echo "Flow12 $versi sudah versi terbaru."; return; }
  fi

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  chmod 755 "$tmp" # supaya apt bisa membaca filenya
  berkas="$tmp/${url##*/}"
  echo "Mengunduh Flow12 $versi..."
  curl -fL --progress-bar "$url" -o "$berkas"

  if [ "$(uname -s)" = "Linux" ]; then
    sudo apt install -y "$berkas"
  else
    mkdir "$tmp/dmg"
    hdiutil attach -quiet -nobrowse -mountpoint "$tmp/dmg" "$berkas"
    rm -rf /Applications/Flow12.app
    cp -R "$tmp/dmg/Flow12.app" /Applications/ || { hdiutil detach -quiet "$tmp/dmg"; gagal "gagal menyalin ke /Applications."; }
    hdiutil detach -quiet "$tmp/dmg"
  fi
  echo "Selesai. Flow12 $versi terpasang. Kalau daemon sedang jalan, hentikan lalu mulai lagi."
}

utama
