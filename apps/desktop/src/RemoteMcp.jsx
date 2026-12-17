import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import Cloudflared from "./Cloudflared";

const MASK = "f12_" + "•".repeat(24);

/** Salin ke clipboard, lalu tampilkan "Tersalin" sebentar di tombolnya. */
function useCopied() {
  const [copied, setCopied] = useState(null);
  const timer = useRef();
  useEffect(() => () => clearTimeout(timer.current), []);
  const mark = (what) => {
    setCopied(what);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(null), 1500);
  };
  return [copied, mark];
}

/**
 * Pengaturan MCP jarak jauh (AI berbasis web lewat HTTP + tunnel buatan user).
 * Disimpan di remote-access.json oleh backend; daemon menyesuaikan servernya
 * sendiri tiap beberapa detik, jadi tidak ada tombol "terapkan".
 */
export default function RemoteMcp({ onError }) {
  const [view, setView] = useState(null);
  const [workflows, setWorkflows] = useState([]);
  const [portText, setPortText] = useState("");
  const [hostText, setHostText] = useState("");
  const [token, setToken] = useState(null); // hanya terisi saat sedang ditampilkan
  const [askNewToken, setAskNewToken] = useState(false);
  const [copied, markCopied] = useCopied();
  const editing = useRef(false);

  const apply = (next) => {
    setView(next);
    setPortText(String(next.port));
    setHostText(next.public_host ?? "");
  };

  const refresh = () =>
    api.remote_status().then((next) => {
      // Polling hanya memperbarui status; isian yang sedang diketik dibiarkan.
      if (editing.current) setView(next);
      else apply(next);
    });

  useEffect(() => {
    refresh().catch(onError);
    api.list_workflows().then(setWorkflows).catch(onError);
    const timer = setInterval(() => refresh().catch(() => {}), 3000);
    return () => clearInterval(timer);
  }, []);

  const run = (call) => call.then(apply).catch(onError);

  if (!view) return null;

  const portChanged = portText !== String(view.port);
  const hostChanged = hostText.trim() !== (view.public_host ?? "");

  const savePort = () => {
    editing.current = false;
    run(api.remote_set_port({ port: Number(portText) }));
  };
  const saveHost = () => {
    editing.current = false;
    run(api.remote_set_host({ host: hostText }));
  };

  const toggleToken = async () => {
    if (token) return setToken(null);
    try {
      setToken((await api.remote_token()) ?? null);
    } catch (e) {
      onError(e);
    }
  };

  const copy = async (what, text) => {
    try {
      await navigator.clipboard.writeText(text);
      markCopied(what);
    } catch (e) {
      onError(e);
    }
  };

  const copyToken = async () => {
    try {
      const value = token ?? (await api.remote_token());
      if (value) await copy("token", value);
    } catch (e) {
      onError(e);
    }
  };

  const renewToken = async () => {
    setAskNewToken(false);
    try {
      const fresh = await api.remote_new_token();
      setToken(fresh);
      refresh().catch(() => {});
    } catch (e) {
      onError(e);
    }
  };

  const state = !view.enabled
    ? { cls: "off", text: "Mati" }
    : view.listening
      ? { cls: "on", text: `Berjalan di 127.0.0.1:${view.port}` }
      : { cls: "wait", text: "Menunggu daemon menyala (disesuaikan tiap beberapa detik)" };

  const allowed = new Set(view.workflows);

  return (
    <div className="remote-mcp">
      <p className="field-hint">
        Untuk AI berbasis web (mis. konektor kustom Claude). Flow12 melayani di komputer ini saja; kamu memasang
        tunnel sendiri (Cloudflare Tunnel, Tailscale Funnel, dll.) ke port di bawah. Siapa pun yang punya URL dan
        token bisa menjalankan workflow yang kamu centang.
      </p>

      <label className="settings-check">
        <input type="checkbox" checked={view.enabled} onChange={(e) => run(api.remote_set_enabled({ enabled: e.target.checked }))} />
        Aktifkan MCP jarak jauh
      </label>
      <div className={`remote-state remote-state-${state.cls}`} role="status">
        <span className="remote-dot" />
        {state.text}
      </div>

      <div className="remote-row">
        <div className="field">
          <label className="field-label">Port lokal</label>
          <input
            className="mono remote-port"
            type="number"
            min="1024"
            max="65535"
            value={portText}
            onFocus={() => (editing.current = true)}
            onChange={(e) => setPortText(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && portChanged && savePort()}
            onBlur={() => (editing.current = false)}
          />
        </div>
        {portChanged && (
          <button className="btn btn-small" onMouseDown={(e) => e.preventDefault()} onClick={savePort}>
            Simpan port
          </button>
        )}
      </div>

      <Cloudflared onError={onError} view={view} run={run} />

      <div className="remote-row">
        <div className="field remote-grow">
          <label className="field-label">Host publik dari tunnel</label>
          <input
            className="mono"
            placeholder="mesin.tailnet.ts.net"
            value={hostText}
            onFocus={() => (editing.current = true)}
            onChange={(e) => setHostText(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && hostChanged && saveHost()}
            onBlur={() => (editing.current = false)}
          />
        </div>
        {hostChanged && (
          <button className="btn btn-small" onMouseDown={(e) => e.preventDefault()} onClick={saveHost}>
            Simpan host
          </button>
        )}
      </div>

      <div className="field">
        <label className="field-label">URL konektor</label>
        {view.connector_url ? (
          <div className="remote-secret">
            <code className="mono remote-value">{view.connector_url}</code>
            <button className="btn btn-small" onClick={() => copy("url", view.connector_url)}>
              {copied === "url" ? "Tersalin" : "Salin"}
            </button>
          </div>
        ) : (
          <small className="field-hint">Isi host publik di atas, lalu URL-nya muncul di sini.</small>
        )}
      </div>

      <div className="field">
        <label className="field-label">Token (header Authorization: Bearer)</label>
        {view.has_token ? (
          <>
            <div className="remote-secret">
              <code className="mono remote-value">{token ?? MASK}</code>
              <button className="btn btn-small" onClick={toggleToken}>
                {token ? "Sembunyikan" : "Tampilkan"}
              </button>
              <button className="btn btn-small" onClick={copyToken}>
                {copied === "token" ? "Tersalin" : "Salin"}
              </button>
              <button className="btn btn-small" onClick={() => setAskNewToken(true)}>
                Buat ulang
              </button>
            </div>
            {askNewToken && (
              <div className="remote-confirm" role="alertdialog">
                <span>Token lama langsung tidak berlaku. Konektor di AI harus dihapus lalu ditambah ulang. Lanjut?</span>
                <button className="btn btn-small" onClick={renewToken}>
                  Ya, buat ulang
                </button>
                <button className="btn btn-small" onClick={() => setAskNewToken(false)}>
                  Batal
                </button>
              </div>
            )}
          </>
        ) : (
          <small className="field-hint">Token dibuat otomatis saat MCP jarak jauh diaktifkan.</small>
        )}
      </div>

      <div className="field">
        <label className="field-label">Workflow yang boleh dipakai AI</label>
        {workflows.length === 0 ? (
          <small className="field-hint">Belum ada workflow.</small>
        ) : (
          <div className="remote-workflows">
            {workflows.map((wf) => (
              <label key={wf.id} className="settings-check">
                <input
                  type="checkbox"
                  checked={allowed.has(wf.id)}
                  onChange={(e) => run(api.remote_set_workflow({ id: wf.id, allowed: e.target.checked }))}
                />
                <span>
                  {wf.name}
                  {!wf.enabled && <em className="remote-note"> nonaktif, tidak bisa dijalankan</em>}
                </span>
              </label>
            ))}
          </div>
        )}
        <small className="field-hint">Kosong berarti AI dari luar tidak bisa melihat atau menjalankan apa pun.</small>
      </div>
    </div>
  );
}
