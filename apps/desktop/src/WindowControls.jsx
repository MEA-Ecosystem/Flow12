import { useEffect, useState } from "react";
import { isTauri } from "./api";
import Icon from "./icons";

// Jendela memakai decorations:false (lihat tauri.conf.json), jadi tombol
// minimize / maximize / close digambar sendiri di sini.
// Di browser biasa tombolnya disembunyikan (kecuali ditambah ?controls di URL untuk pratinjau).
const preview = typeof window !== "undefined" && new URLSearchParams(window.location.search).has("controls");

export const hasWindowControls = isTauri || preview;

export default function WindowControls() {
  const [win, setWin] = useState(null);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isTauri) return undefined;
    let off;
    let alive = true;
    (async () => {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const w = getCurrentWindow();
      if (!alive) return;
      setWin(w);
      setMaximized(await w.isMaximized());
      off = await w.onResized(async () => setMaximized(await w.isMaximized()));
    })();
    return () => {
      alive = false;
      off?.();
    };
  }, []);

  if (!hasWindowControls) return null;

  return (
    <div className="winctl" role="group" aria-label="Kontrol jendela">
      <button onClick={() => win?.minimize()} title="Minimize" aria-label="Minimize">
        <Icon name="minus" size={15} />
      </button>
      <button onClick={() => win?.toggleMaximize()} title={maximized ? "Kembalikan" : "Maximize"} aria-label={maximized ? "Kembalikan ukuran" : "Maximize"}>
        <Icon name={maximized ? "restore" : "square"} size={13} strokeWidth={2} />
      </button>
      <button className="winctl-close" onClick={() => win?.close()} title="Tutup" aria-label="Tutup">
        <Icon name="x" size={15} />
      </button>
    </div>
  );
}
