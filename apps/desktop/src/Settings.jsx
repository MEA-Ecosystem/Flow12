import { useEffect, useState } from "react";
import { api } from "./api";
import { AlertSettings } from "./Alerts";
import Icon from "./icons";

export default function Settings({ onClose, onError, onCopyMcp }) {
  const [autostart, setAutostart] = useState(null); // null = belum diketahui

  const refresh = () => api.autostart_enabled().then(setAutostart).catch(onError);
  useEffect(() => {
    refresh();
    const onKey = (e) => e.key === "Escape" && onClose();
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
    <div className="overlay settings-overlay" onClick={onClose}>
      <div className="modal settings" role="dialog" aria-label="Pengaturan" onClick={(e) => e.stopPropagation()}>
        <header className="modal-head">
          <span className="fp-icon">
            <Icon name="settings" size={17} />
          </span>
          <h2>Pengaturan</h2>
          <span className="spacer" />
          <button className="icon-btn icon-btn-sm" onClick={onClose} aria-label="Tutup">
            <Icon name="x" size={15} />
          </button>
        </header>
        <div className="settings-body">
          <section>
            <h3>Daemon</h3>
            <label className="settings-check">
              <input type="checkbox" checked={autostart === true} disabled={autostart === null} onChange={(e) => toggle(e.target.checked)} />
              Nyalakan otomatis saat login
            </label>
          </section>
          <section>
            <h3>Peringatan</h3>
            <AlertSettings onError={onError} />
          </section>
          <section>
            <h3>Asisten AI (MCP)</h3>
            <button className="btn btn-small" onClick={onCopyMcp}>
              Salin konfigurasi MCP
            </button>
          </section>
        </div>
      </div>
    </div>
  );
}
