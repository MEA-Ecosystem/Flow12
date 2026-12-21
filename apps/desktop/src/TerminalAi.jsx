import { useEffect, useState } from "react";
import { api, pickFolder } from "./api";
import Icon from "./icons";

/**
 * Pengaturan terminal untuk AI (alat terminal_* di MCP). Pilihannya di tanganmu,
 * seperti izin workflow untuk AI: centang AI lokal, centang AI jarak jauh, dan
 * (opsional) batasi folder kerja AI. Semua mati secara bawaan. Disimpan di
 * terminal-ai.json; AI lewat MCP tidak punya jalan untuk mengubahnya.
 */
export default function TerminalAi({ onError }) {
  const [s, setS] = useState(null);

  // Sekali saat dibuka. `onError` sengaja tidak jadi dependensi: identitasnya bisa berganti tiap render.
  useEffect(() => {
    api.term_ai_get().then(setS).catch(onError);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const save = async (patch) => {
    const next = { ...s, ...patch };
    setS(next); // tampil langsung; dikoreksi dari yang benar-benar tersimpan
    try {
      setS(await api.term_ai_set({ settings: next }));
    } catch (e) {
      setS(s);
      onError?.(e);
    }
  };

  const addFolder = async () => {
    try {
      const dir = await pickFolder();
      if (dir) await save({ dirs: [...s.dirs, dir] });
    } catch (e) {
      onError?.(e);
    }
  };

  if (!s) return null;
  return (
    <div className="term-ai">
      <h3 className="term-ai-title">Terminal untuk AI</h3>
      <p className="field-hint nav-intro">
        Biarkan asisten AI menjalankan perintah di terminal yang kamu lihat sendiri (tab bertanda AI). Perintah berjalan dengan hak aksesmu. Aplikasi AI-nya biasanya sudah meminta izinmu sebelum memanggil alat ini.
      </p>

      <div className="term-ai-checks">
        <label className="term-ai-check">
          <input type="checkbox" checked={s.local} onChange={(e) => save({ local: e.target.checked })} />
          <div>
            <strong>AI di komputer ini</strong>
            <span>Aplikasi AI yang tersambung lewat konfigurasi MCP lokal (stdio).</span>
          </div>
        </label>
        <label className="term-ai-check">
          <input type="checkbox" checked={s.remote} onChange={(e) => save({ remote: e.target.checked })} />
          <div>
            <strong>AI jarak jauh (web / HTTPS)</strong>
            <span>AI web yang tersambung lewat MCP jarak jauh. MCP jarak jauhnya harus sudah dinyalakan di Pengaturan.</span>
          </div>
        </label>
        <label className="term-ai-check">
          <input type="checkbox" checked={s.restrict_dirs} onChange={(e) => save({ restrict_dirs: e.target.checked })} />
          <div>
            <strong>Batasi folder kerja AI</strong>
            <span>AI hanya bekerja di dalam folder yang kamu pilih. Kalau dicentang tanpa folder, AI tidak bisa membuka terminal.</span>
          </div>
        </label>
      </div>

      {s.restrict_dirs && (
        <div className="term-ai-dirs">
          {s.dirs.map((d) => (
            <div className="term-ai-dir" key={d}>
              <span>{d}</span>
              <button className="icon-btn icon-btn-sm" title="Hapus dari daftar" aria-label={`Hapus ${d}`} onClick={() => save({ dirs: s.dirs.filter((x) => x !== d) })}>
                <Icon name="x" size={13} />
              </button>
            </div>
          ))}
          <div>
            <button className="btn btn-small" onClick={addFolder}>
              Tambah folder
            </button>
          </div>
        </div>
      )}

      <p className="term-ai-note">
        Batas folder menjaga tempat AI bekerja: terminal dibuka di sana, dan kalau perintahnya berpindah keluar, folder dikembalikan. Perintah yang langsung menyebut path lain (mis. <code>rm /etc/x</code>) tidak dicegah. Saat ini mendukung shell bash, zsh, dan sh; PowerShell belum.
      </p>
    </div>
  );
}
