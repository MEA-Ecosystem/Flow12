import { useEffect, useState } from "react";
import { api } from "./api";

/** Izin AI melihat layar dan memakai mouse serta keyboard. Mati secara bawaan. */
export default function ScreenAi({ onError }) {
  const [s, setS] = useState(null);

  // Dibaca ulang saat jendela difokuskan: tombol stop GNOME bisa mencabut izin dari luar.
  useEffect(() => {
    const load = () => api.screen_ai_get().then(setS).catch(onError);
    load();
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (!s) return null;
  const save = async (patch) => {
    try {
      setS(await api.screen_ai_set({ settings: { ...s, ...patch } }));
    } catch (e) {
      onError?.(e);
    }
  };
  const check = (key, title, hint) => (
    <label className="term-ai-check">
      <input type="checkbox" checked={s[key]} onChange={(e) => save({ [key]: e.target.checked })} />
      <div>
        <strong>{title}</strong>
        <span>{hint}</span>
      </div>
    </label>
  );

  return (
    <div className="term-ai">
      <h3 className="term-ai-title">Kontrol layar untuk AI</h3>
      <p className="field-hint nav-intro">
        AI bisa melihat layarmu, mengklik, dan mengetik. Untuk sekarang hanya Linux (GNOME). Sistem akan meminta izinmu saat pertama dipakai.
      </p>
      <div className="term-ai-checks">
        {check("local", "AI di komputer ini", "Aplikasi AI lewat MCP lokal.")}
        {check("remote", "AI jarak jauh (web / HTTPS)", "Lewat MCP jarak jauh. Siapa pun yang punya aksesnya bisa melihat layarmu.")}
      </div>
      <p className="term-ai-note">
        Gambar layar, termasuk password atau chat yang sedang terbuka, dikirim ke penyedia AI. Untuk menghentikan: hilangkan centang, atau tekan tombol stop berbagi layar di panel GNOME (mematikan kedua izin).
      </p>
    </div>
  );
}
