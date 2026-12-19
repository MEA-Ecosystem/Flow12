import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import Cloudflared from "./Cloudflared";
import CloudflareNamed from "./CloudflareNamed";
import CloudflareGuide from "./CloudflareGuide";
import TailscalePanel from "./TailscalePanel";
import { NavRow } from "./SettingsNav";

const MASK = "f12_" + "•".repeat(24);

const MODES = [
  {
    id: "try",
    title: "Coba cepat",
    text: "Tanpa akun. Alamat berganti tiap tunnel dinyalakan ulang, jadi konektor di AI perlu diperbarui.",
  },
  {
    id: "normal",
    title: "Normal",
    text: "Pakai akun Cloudflare atau Tailscale milikmu. Alamatnya tetap, cukup dipasang sekali di AI.",
  },
];

const PROVIDERS = [
  { id: "cloudflare", title: "Cloudflare", text: "Tunnel bernama dengan alamatmu sendiri. Butuh akun Cloudflare." },
  { id: "tailscale", title: "Tailscale", text: "Alamat tetap *.ts.net lewat Funnel. Butuh akun Tailscale." },
];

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
export default function RemoteMcp({ onError, page = null, go = () => {} }) {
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

  // Ringkasan singkat untuk baris menu.
  const modeText = view.mode === "try" ? "Coba cepat" : view.provider === "tailscale" ? "Tailscale" : "Cloudflare";
  const hints = {
    koneksi: `${modeText} · port ${view.port}`,
    akses: view.connector_url ? (view.has_token ? "URL dan token siap" : "URL siap") : "Belum ada host publik",
    workflow: workflows.length === 0 ? "Belum ada workflow" : `${allowed.size} dari ${workflows.length} diizinkan`,
  };

  if (page === "panduan") return <CloudflareGuide port={view.port} />;

  if (page === "koneksi") {
    return (
      <div className="remote-mcp">
        <section className="remote-section">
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
        </section>

        <section className="remote-section">
          <div className="field">
            <label className="field-label">Cara terhubung</label>
            <div className="remote-choices" role="radiogroup" aria-label="Cara terhubung">
              {MODES.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  role="radio"
                  aria-checked={view.mode === m.id}
                  className={`remote-choice${view.mode === m.id ? " is-active" : ""}`}
                  onClick={() => view.mode !== m.id && run(api.remote_set_mode({ mode: m.id }))}
                >
                  <strong>{m.title}</strong>
                  <span>{m.text}</span>
                </button>
              ))}
            </div>
          </div>

          {view.mode === "try" ? (
            <Cloudflared onError={onError} view={view} run={run} />
          ) : (
            <div className="field">
              <label className="field-label">Penyedia tunnel</label>
              <div className="remote-choices" role="radiogroup" aria-label="Penyedia tunnel">
                {PROVIDERS.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    role="radio"
                    aria-checked={view.provider === p.id}
                    className={`remote-choice${view.provider === p.id ? " is-active" : ""}`}
                    onClick={() => view.provider !== p.id && run(api.remote_set_provider({ provider: p.id }))}
                  >
                    <strong>{p.title}</strong>
                    <span>{p.text}</span>
                  </button>
                ))}
              </div>
            </div>
          )}

          {view.mode === "normal" && view.provider === "cloudflare" && (
            <CloudflareNamed onError={onError} view={view} run={run} onGuide={() => go("panduan")} />
          )}
          {view.mode === "normal" && view.provider === "tailscale" && (
            <TailscalePanel onError={onError} view={view} run={run} onAccess={() => go("akses")} />
          )}
        </section>

        <section className="remote-section">
          <div className="remote-row">
            <div className="field remote-grow">
              <label className="field-label">{view.mode === "try"
                ? "Host publik (terisi otomatis oleh tunnel)"
                : view.provider === "tailscale"
                  ? "Host publik (terisi otomatis oleh Tailscale)"
                  : "Host publik (hostname tunnel milikmu)"}</label>
              <input
                className="mono"
                placeholder={view.mode === "try" ? "terisi otomatis" : view.provider === "tailscale" ? "mesin.tailnet.ts.net" : "mcp.domainmu.com"}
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
        </section>
      </div>
    );
  }

  if (page === "akses") {
    return (
      <div className="remote-mcp">
        <section className="remote-section">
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
              <small className="field-hint">Isi host publik di Koneksi &amp; tunnel, lalu URL-nya muncul di sini.</small>
            )}
          </div>
        </section>

        <section className="remote-section">
          <div className="field">
            <label className="field-label">Token / Kunci API (dikirim sebagai Authorization: Bearer)</label>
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
        </section>
      </div>
    );
  }

  if (page === "workflow") {
    return (
      <div className="remote-mcp">
        <section className="remote-section">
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
        </section>
      </div>
    );
  }

  // Menu utama MCP jarak jauh: saklar + status + tiga sub-halaman.
  return (
    <div className="remote-mcp">
      <section className="remote-section">
        <label className="settings-check">
          <input type="checkbox" checked={view.enabled} onChange={(e) => run(api.remote_set_enabled({ enabled: e.target.checked }))} />
          Aktifkan MCP jarak jauh
        </label>
        <div className={`remote-state remote-state-${state.cls}`} role="status">
          <span className="remote-dot" />
          {state.text}
        </div>
        <p className="field-hint">
          Untuk AI berbasis web (mis. konektor kustom Claude). Flow12 melayani di komputer ini saja dan dijangkau lewat
          tunnel. Siapa pun yang punya URL dan token bisa menjalankan workflow yang kamu centang.
        </p>
      </section>

      <div className="nav-list">
        <NavRow icon="globe" title="Koneksi & tunnel" hint={hints.koneksi} onClick={() => go("koneksi")} />
        <NavRow icon="key" title="URL & token" hint={hints.akses} onClick={() => go("akses")} />
        <NavRow icon="workflows" title="Workflow untuk AI" hint={hints.workflow} onClick={() => go("workflow")} />
      </div>
    </div>
  );
}
