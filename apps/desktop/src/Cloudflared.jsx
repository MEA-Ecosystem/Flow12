import { useEffect, useRef, useState } from "react";
import { api } from "./api";

const mb = (bytes) => (bytes / 1024 / 1024).toFixed(1);

/** Kalimat status tunnel untuk pengguna, dari niat (view.tunnel) dan laporan daemon. */
function tunnelLine(view) {
  const state = view.tunnel_state ?? { phase: "stopped" };
  if (!view.tunnel) return { tone: "off", text: "Tunnel mati" };
  if (!view.enabled) return { tone: "wait", text: "Menunggu MCP jarak jauh diaktifkan" };
  if (!view.listening) return { tone: "wait", text: "Menunggu daemon menyala..." };
  switch (state.phase) {
    case "running":
      return { tone: "on", text: `Tunnel hidup: https://${state.host}` };
    case "failed":
      return { tone: "fail", text: `${state.message ?? "Tunnel gagal"}. Mencoba lagi otomatis.` };
    case "starting":
      return { tone: "wait", text: state.message ?? "Menyambung ke Cloudflare..." };
    default:
      return { tone: "wait", text: "Menyiapkan tunnel..." };
  }
}

/**
 * Pasang dan jalankan cloudflared dari UI. Tidak ada yang diunduh atau
 * dibuka ke internet sebelum user menyetujui penjelasannya. Tunnel
 * dijalankan daemon; UI hanya mencatat niat dan membaca laporannya.
 */
export default function Cloudflared({ onError, view, run }) {
  const [status, setStatus] = useState(null);
  const [plan, setPlan] = useState(null); // rencana pemasangan yang menunggu persetujuan
  const [askTunnel, setAskTunnel] = useState(false);
  const [busy, setBusy] = useState(null); // "plan" | "install" | "remove"

  useEffect(() => {
    api.cloudflared_status().then(setStatus).catch(onError);
  }, []);

  const guard = async (name, work) => {
    setBusy(name);
    try {
      await work();
    } catch (e) {
      onError(e);
    } finally {
      setBusy(null);
    }
  };

  const askPlan = () => guard("plan", async () => setPlan(await api.cloudflared_plan()));
  const install = () =>
    guard("install", async () => {
      const approved = plan.version;
      setPlan(null);
      setStatus(await api.cloudflared_install({ version: approved }));
    });
  const remove = () => guard("remove", async () => setStatus(await api.cloudflared_remove()));

  const startTunnel = () => {
    setAskTunnel(false);
    run(api.remote_set_tunnel({ enabled: true }));
  };

  if (!status) return null;
  const line = tunnelLine(view);

  return (
    <div className="field">
      <label className="field-label">Tunnel (cloudflared)</label>

      {status.installed ? (
        <>
          <div className="remote-secret">
            <span className="remote-value-plain">
              Terpasang{status.version ? ` · versi ${status.version}` : ""}
              {status.managed ? " · dipasang oleh Flow12" : " · sudah ada di komputer ini"}
            </span>
            {status.managed && !view.tunnel && (
              <button className="btn btn-small" disabled={busy !== null} onClick={remove}>
                {busy === "remove" ? "Menghapus..." : "Hapus"}
              </button>
            )}
          </div>
          <small className="field-hint mono remote-path">{status.path}</small>

          <div className={`remote-state remote-state-${line.tone}`} role="status">
            <span className="remote-dot" />
            {line.text}
          </div>

          {askTunnel ? (
            <div className="remote-box" role="alertdialog" aria-label="Konfirmasi menyalakan tunnel">
              <strong>Nyalakan tunnel ke internet?</strong>
              <span>
                Selama menyala, port {view.port} di komputer ini bisa dijangkau lewat alamat acak
                https://....trycloudflare.com. Hanya permintaan dengan token yang benar yang diterima, dan AI hanya bisa
                memakai workflow yang kamu centang.
              </span>
              <span>
                Tunnel tanpa akun Cloudflare tidak punya jaminan uptime, dan alamatnya berganti setiap tunnel dinyalakan
                ulang. Setelah berganti, konektor di Claude harus diedit dengan URL yang baru.
              </span>
              <div className="remote-secret">
                <button className="btn btn-small" onClick={startTunnel}>
                  Nyalakan
                </button>
                <button className="btn btn-small" onClick={() => setAskTunnel(false)}>
                  Batal
                </button>
              </div>
            </div>
          ) : view.tunnel ? (
            <>
              <div className="remote-secret">
                <button className="btn btn-small" onClick={() => run(api.remote_restart_tunnel())}>
                  Nyalakan ulang
                </button>
                <button className="btn btn-small" onClick={() => run(api.remote_set_tunnel({ enabled: false }))}>
                  Matikan
                </button>
              </div>
              <small className="field-hint">
                Menyalakan ulang mengganti alamat tunnel. Host publik dan URL konektor di bawah ikut berubah sendiri;
                konektor di Claude perlu diedit lagi.
              </small>
            </>
          ) : (
            <>
              <div className="remote-secret">
                <button className="btn btn-small" disabled={!view.enabled} onClick={() => setAskTunnel(true)}>
                  Nyalakan tunnel
                </button>
              </div>
              {!view.enabled && (
                <small className="field-hint">Aktifkan MCP jarak jauh di atas dulu, baru tunnel bisa dinyalakan.</small>
              )}
            </>
          )}
        </>
      ) : !status.supported ? (
        <small className="field-hint">
          Pemasangan otomatis belum tersedia untuk sistem ini. Pasang cloudflared sendiri dari developers.cloudflare.com,
          lalu buka Pengaturan ini lagi.
        </small>
      ) : plan ? (
        <div className="remote-box" role="alertdialog" aria-label="Konfirmasi pemasangan cloudflared">
          <strong>Pasang cloudflared {plan.version}?</strong>
          <dl>
            <dt>Sumber</dt>
            <dd>{plan.source} (rilis resmi Cloudflare)</dd>
            <dt>File</dt>
            <dd>
              {plan.asset}
              {plan.size ? ` · ${mb(plan.size)} MB` : ""}
            </dd>
            <dt>Disimpan di</dt>
            <dd className="mono">{plan.dest}</dd>
            <dt>Pemeriksaan</dt>
            <dd>Hash SHA256 dicocokkan dengan catatan rilis. Kalau tidak cocok, file dibuang dan tidak dipasang.</dd>
          </dl>
          <div className="remote-secret">
            <button className="btn btn-small" onClick={install}>
              Unduh dan pasang
            </button>
            <button className="btn btn-small" onClick={() => setPlan(null)}>
              Batal
            </button>
          </div>
        </div>
      ) : (
        <>
          <small className="field-hint">
            Belum terpasang. cloudflared membuat alamat https publik sementara menuju Flow12 di komputer ini, tanpa akun
            dan tanpa mengatur router.
          </small>
          <div className="remote-secret">
            <button className="btn btn-small" disabled={busy !== null} onClick={askPlan}>
              {busy === "plan" ? "Memeriksa rilis terbaru..." : busy === "install" ? "Mengunduh dan memasang..." : "Pasang cloudflared"}
            </button>
          </div>
        </>
      )}
      {busy === "install" && status.installed && <small className="field-hint">Mengunduh dan memasang...</small>}
    </div>
  );
}
