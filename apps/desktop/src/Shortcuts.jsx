import { useEffect } from "react";
import Icon from "./icons";

export const SHORTCUT_GROUPS = [
  [
    "Umum",
    [
      ["Cari node & perintah", "Ctrl+K"],
      ["Simpan workflow", "Ctrl+S"],
      ["Jalankan workflow", "Ctrl+Enter"],
      ["Daftar workflow", "Ctrl+B"],
      ["Workflow baru", "Ctrl+N"],
      ["Impor dari file", "Ctrl+O"],
      ["Pintasan keyboard", "Ctrl+/"],
    ],
  ],
  [
    "Kanvas",
    [
      ["Undo", "Ctrl+Z"],
      ["Redo", "Ctrl+Shift+Z"],
      ["Duplikat node terpilih", "Ctrl+D"],
      ["Hapus node terpilih", "Delete"],
      ["Pas-kan tampilan", "Ctrl+0"],
      ["Perbesar / perkecil", "Scroll"],
      ["Batalkan pilihan", "Esc"],
    ],
  ],
  [
    "Panel",
    [
      ["Node Library", "Ctrl+Space"],
      ["Inspector", "Ctrl+I"],
      ["Execution Console", "Ctrl+J"],
      ["Terminal", "Ctrl+`"],
      ["Tutup panel yang aktif", "Esc"],
      ["Lipat / buka panel", "Klik 2× header"],
      ["Snap ke tepi", "Seret panel ke sisi"],
    ],
  ],
  [
    "Terminal",
    [
      ["Buka / sembunyikan terminal", "Ctrl+`"],
      ["Salin teks terpilih", "Ctrl+Shift+C"],
      ["Tempel", "Ctrl+Shift+V"],
      ["Hentikan proses yang berjalan", "Ctrl+C"],
      ["Ubah tinggi panel", "Seret tepi atas"],
    ],
  ],
];

export default function Shortcuts({ open, onClose }) {
  useEffect(() => {
    if (!open) return undefined;
    const onKey = (e) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div className="overlay" onClick={onClose}>
      <div className="modal shortcuts" role="dialog" aria-label="Pintasan keyboard" onClick={(e) => e.stopPropagation()}>
        <header className="modal-head">
          <span className="fp-icon">
            <Icon name="keyboard" size={17} />
          </span>
          <h2>Pintasan keyboard</h2>
          <span className="spacer" />
          <button className="icon-btn icon-btn-sm" onClick={onClose} aria-label="Tutup">
            <Icon name="x" size={15} />
          </button>
        </header>
        <div className="shortcut-cols">
          {SHORTCUT_GROUPS.map(([title, rows]) => (
            <section key={title}>
              <h3>{title}</h3>
              <ul>
                {rows.map(([label, keys]) => (
                  <li key={label}>
                    <span>{label}</span>
                    <span className="keys">
                      {!/^(Klik|Seret)/.test(keys)
                        ? keys.split("+").map((k) => <kbd key={k}>{k}</kbd>)
                        : <em>{keys}</em>}
                    </span>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}
