"""Menaikkan versi di Cargo.toml, tauri.conf.json, dan package.json.

Pakai: python3 scripts/naikkan-versi.py kecil|menengah|besar
Mencetak versi baru.
"""
import datetime
import pathlib
import re
import sys

FILES = {
    "Cargo.toml": r'(?m)^(version = ")(\d+\.\d+\.\d+)(")',
    "apps/desktop/src-tauri/tauri.conf.json": r'("version": ")(\d+\.\d+\.\d+)(")',
    "apps/desktop/package.json": r'("version": ")(\d+\.\d+\.\d+)(")',
}


def naik(versi, tingkat):
    besar, menengah, kecil = map(int, versi.split("."))
    return {
        "besar": f"{besar + 1}.0.0",
        "menengah": f"{besar}.{menengah + 1}.0",
        "kecil": f"{besar}.{menengah}.{kecil + 1}",
    }[tingkat]


def main(tingkat):
    teks = {nama: pathlib.Path(nama).read_text(encoding="utf-8") for nama in FILES}
    # tauri.conf.json jadi acuan: itu versi yang tampil di installer.
    acuan = "apps/desktop/src-tauri/tauri.conf.json"
    baru = naik(re.search(FILES[acuan], teks[acuan])[2], tingkat)
    for nama, pola in FILES.items():
        hasil, jumlah = re.subn(pola, rf"\g<1>{baru}\g<3>", teks[nama], count=1)
        if jumlah != 1:
            sys.exit(f"nomor versi tidak ditemukan di {nama}")
        pathlib.Path(nama).write_text(hasil, encoding="utf-8")
    catat(baru)
    print(baru)


def catat(versi):
    """Memindahkan isi [Unreleased] di CHANGELOG ke bagian versi baru."""
    berkas = pathlib.Path("CHANGELOG.md")
    isi = berkas.read_text(encoding="utf-8")
    judul = "## [Unreleased]\n"
    if judul not in isi:
        sys.exit("bagian [Unreleased] tidak ada di CHANGELOG.md")
    tanggal = datetime.date.today().isoformat()
    baru = f"{judul}\n## [{versi}] - {tanggal}\n"
    berkas.write_text(isi.replace(judul, baru, 1), encoding="utf-8")


main(sys.argv[1])
