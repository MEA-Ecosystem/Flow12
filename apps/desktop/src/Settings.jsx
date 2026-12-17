import { useEffect, useState } from "react";
import { api } from "./api";
import { AlertSettings } from "./Alerts";
import RemoteMcp from "./RemoteMcp";

export default function Settings({ onClose, onError, onCopyMcp, confirmDaemon = false, onConfirmDaemon = () => {} }) {
  const [autostart, setAutostart] = useState(null); // null = belum diketahui

  const [toTray, setToTray] = useState(false);
  useEffect(() => {
    api.get_close_to_tray().then(setToTray).catch(onError);
  }, []);
  const toggleTray = (enabled) => api.set_close_to_tray({ enabled }).then(() => setToTray(enabled)).catch(onError);

  const [showTray, setShowTray] = useState(true);
  useEffect(() => {
    api.get_show_tray().then(setShowTray).catch(onError);
  }, []);
  const toggleShow = (enabled) => api.set_show_tray({ enabled }).then(() => setShowTray(enabled)).catch(onError);

  const refresh = () => api.autostart_enabled().then(setAutostart).catch(onError);
  useEffect(() => {
    refresh();
    // Panel yang melayang di atas halaman ditutup lebih dulu.
    const onKey = (e) => e.key === "Escape" && !document.querySelector(".drawer, .daemon-pop") && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const toggle = async (enabled) => {
    setAutostart(null);
    try {
      await api.set_autostart({ enabled });
    } catch (e) {
      onError(e);
    }
    refresh();
  };

  return (
    <div className="settings-page" aria-label="Pengaturan">
      <div className="settings-wrap">
        <h1>Pengaturan</h1>
        <section>
          <h2>Daemon</h2>
          <label className="settings-check">
            <input type="checkbox" checked={autostart === true} disabled={autostart === null} onChange={(e) => toggle(e.target.checked)} />
            Nyalakan daemon (dan ikon tray) saat login
          </label>
          <label className="settings-check">
            <input type="checkbox" checked={confirmDaemon} onChange={(e) => onConfirmDaemon(e.target.checked)} />
            Minta konfirmasi sebelum menyalakan atau mematikan daemon
          </label>
          <label className="settings-check">
            <input type="checkbox" checked={showTray} onChange={(e) => toggleShow(e.target.checked)} />
            Tampilkan ikon tray
          </label>
          <label className="settings-check">
            <input type="checkbox" checked={toTray && showTray} disabled={!showTray} onChange={(e) => toggleTray(e.target.checked)} />
            Tetap di tray saat jendela ditutup
          </label>
        </section>
        <section>
          <h2>Peringatan</h2>
          <AlertSettings onError={onError} />
        </section>
        <section>
          <h2>Asisten AI (MCP)</h2>
          <button className="btn btn-small" onClick={onCopyMcp}>
            Salin konfigurasi MCP
          </button>
        </section>
        <section>
          <h2>MCP jarak jauh (AI berbasis web)</h2>
          <RemoteMcp onError={onError} />
        </section>
      </div>
    </div>
  );
}
