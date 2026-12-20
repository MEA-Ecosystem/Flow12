import { useEffect, useState } from "react";
import { api } from "./api";

const CHOICES = [
  {
    id: "off",
    title: "Mati",
    text: "AI tidak bisa memakai terminal sama sekali. Ini bawaan.",
  },
  {
    id: "ask",
    title: "Tanya dulu",
    text: "AI bisa membuka terminal sendiri (tab bertanda AI), tapi tiap perintahnya menunggu izinmu di Flow12.",
  },
];

/**
 * Pengaturan terminal untuk AI (alat terminal_* di MCP). Disimpan di
 * terminal-ai.json; hanya bisa diubah dari sini. AI lewat MCP tidak punya
 * jalan untuk mengubahnya, dan akses jarak jauh tidak pernah mendapat terminal.
 */
export default function TerminalAi({ onError }) {
  const [mode, setMode] = useState(null);

  // Sekali saat dibuka. `onError` sengaja tidak jadi dependensi: identitasnya bisa berganti tiap render.
  useEffect(() => {
    api.term_ai_mode().then(setMode).catch(onError);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const choose = async (next) => {
    if (next === mode) return;
    try {
      await api.term_ai_set_mode({ mode: next });
      setMode(next);
    } catch (e) {
      onError?.(e);
    }
  };

  return (
    <div className="term-ai">
      <h3 className="term-ai-title">Terminal untuk AI</h3>
      <p className="field-hint nav-intro">
        Biarkan asisten AI di komputer ini menjalankan perintah di terminal yang kamu lihat sendiri. Hanya berlaku untuk AI lokal; AI jarak jauh tidak pernah mendapat terminal.
      </p>
      <div className="remote-choices" role="radiogroup" aria-label="Akses terminal untuk AI">
        {CHOICES.map((c) => (
          <button
            key={c.id}
            type="button"
            role="radio"
            aria-checked={mode === c.id}
            className={`remote-choice${mode === c.id ? " is-active" : ""}`}
            onClick={() => choose(c.id)}
            disabled={mode === null}
          >
            <strong>{c.title}</strong>
            <span>{c.text}</span>
          </button>
        ))}
      </div>
      <p className="field-hint">Saat ini mendukung shell bash, zsh, dan sh. PowerShell belum didukung.</p>
    </div>
  );
}
