"""Mencetak bagian CHANGELOG.md untuk satu versi. Pakai: catatan-rilis.py v0.2.0"""
import pathlib
import re
import sys

versi = re.escape(sys.argv[1].lstrip("v"))
isi = pathlib.Path("CHANGELOG.md").read_text(encoding="utf-8")
hasil = re.search(rf"(?ms)^## \[{versi}\][^\n]*\n(.*?)(?=^## \[|^---|\Z)", isi)
print(hasil[1].strip() if hasil else "")
