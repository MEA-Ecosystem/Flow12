import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import { AlertSettings } from "./Alerts";
import BrowserAi from "./BrowserAi";
import McpServers from "./McpServers";
import RemoteMcp from "./RemoteMcp";
import ScreenAi from "./ScreenAi";
import TerminalAi from "./TerminalAi";
import { NavRow, NavHead } from "./SettingsNav";

// Judul tiap halaman. Kuncinya dipakai sebagai jalur: ["remote", "koneksi"].
const TITLES = {
  daemon: "Daemon & tray",
  alerts: "Peringatan",
  mcp: "Asisten AI (MCP)",
  remote: "MCP jarak jauh",
  servers: "Server MCP",
  browser: "Browser AI",
};

export default function Settings({ onClose, onError, onCopyMcp, confirmDaemon = false, onConfirmDaemon = () => {} }) {
  // Jalur halaman: [] = menu utama, ["remote"] = satu tingkat masuk, dst.
  const [path, setPath] = useState([]);
  const pathRef = useRef(path);
  pathRef.current = path;
  const go = (...next) => setPath(next);
  const back = () => setPath(stepBack);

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
    // Esc: mundur satu tingkat dulu; baru menutup di menu utama.
    // Panel yang melayang di atas halaman ditutup lebih dulu.
    const onKey = (e) => {
      if (e.key !== "Escape" || document.querySelector(".drawer, .daemon-pop")) return;
      if (pathRef.current.length > 0) setPath(stepBack);
      else onClose();
    };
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

  const [top, sub] = path;

  // Tombol kembali di tingkat pertama mengarah ke "Pengaturan", di tingkat kedua ke induknya.
  const head = top && (
    <NavHead
      backLabel={sub === "panduan" ? remoteTitle("koneksi") : sub ? TITLES[top] : "Pengaturan"}
      title={sub ? remoteTitle(sub) : TITLES[top]}
      onBack={back}
    />
  );

  return (
    <div className="settings-page" aria-label="Pengaturan">
      <div className={`settings-wrap${sub === "panduan" || top === "browser" ? " is-wide" : ""}`}>
        {!top && <h1>Pengaturan</h1>}

        {!top && (
          <div className="nav-list nav-page">
            <NavRow icon="power" title={TITLES.daemon} hint="Mulai saat login, ikon tray, konfirmasi" onClick={() => go("daemon")} />
            <NavRow icon="alertCircle" title={TITLES.alerts} hint="Notifikasi dan alarm saat workflow gagal" onClick={() => go("alerts")} />
            <NavRow icon="sparkle" title={TITLES.mcp} hint="Salin konfigurasi untuk asisten AI di komputer ini" onClick={() => go("mcp")} />
            <NavRow icon="globe" title={TITLES.remote} hint="Hubungkan AI berbasis web lewat tunnel" onClick={() => go("remote")} />
            <NavRow icon="sparkle" title={TITLES.servers} hint="Pakai tool dari server MCP lain, mis. Blender" onClick={() => go("servers")} />
            <NavRow icon="globe" title={TITLES.browser} hint="Browser khusus AI: akun, izin, dan tampilan langsung" onClick={() => go("browser")} />
          </div>
        )}

        {top === "browser" && (
          <div className="nav-page">
            {head}
            <BrowserAi onError={onError} />
          </div>
        )}

        {top === "servers" && (
          <div className="nav-page">
            {head}
            <McpServers onError={onError} />
          </div>
        )}

        {top === "daemon" && (
          <div className="nav-page">
            {head}
            <section>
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
          </div>
        )}

        {top === "alerts" && (
          <div className="nav-page">
            {head}
            <section>
              <AlertSettings onError={onError} />
            </section>
          </div>
        )}

        {top === "mcp" && (
          <div className="nav-page">
            {head}
            <section>
              <p className="field-hint nav-intro">Salin konfigurasi ini ke asisten AI yang berjalan di komputer yang sama dengan Flow12.</p>
              <button className="btn btn-small" onClick={onCopyMcp}>
                Salin konfigurasi MCP
              </button>
            </section>
            <section>
              <TerminalAi onError={onError} />
              <ScreenAi onError={onError} />
            </section>
          </div>
        )}

        {top === "remote" && (
          <div className="nav-page">
            {head}
            <RemoteMcp onError={onError} page={sub ?? null} go={(p) => go("remote", p)} />
          </div>
        )}
      </div>
    </div>
  );
}

// Mundur satu tingkat; panduan Cloudflare kembali ke Koneksi & tunnel, bukan ke menu MCP jarak jauh.
function stepBack(p) {
  return p[p.length - 1] === "panduan" ? ["remote", "koneksi"] : p.slice(0, -1);
}

function remoteTitle(id) {
  return { koneksi: "Koneksi & tunnel", akses: "URL & token", workflow: "Workflow untuk AI", panduan: "Panduan Cloudflare" }[id] ?? id;
}
