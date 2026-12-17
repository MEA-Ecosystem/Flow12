import { useEffect, useRef, useState } from "react";
import { api } from "./api";

const mb = (bytes) => (bytes / 1024 / 1024).toFixed(1);
const quote = (path) => (/\s/.test(path) ? `"${path}"` : path);

/**
 * Memasang cloudflared (alat tunnel Cloudflare) dari UI. Tidak ada yang
 * diunduh sebelum user menyetujui rencananya: versi, sumber, ukuran, folder
 * tujuan, dan pemeriksaan hash.
 */
export default function Cloudflared({ onError, port }) {
  const [status, setStatus] = useState(null);
  const [plan, setPlan] = useState(null); // rencana yang menunggu persetujuan
  const [busy, setBusy] = useState(null); // "plan" | "install" | "remove"
  const [copied, setCopied] = useState(false);
  const timer = useRef();
  useEffect(() => () => clearTimeout(timer.current), []);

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

  const command = status?.path ? `${quote(status.path)} tunnel --url http://127.0.0.1:${port}` : "";
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setCopied(false), 1500);
    } catch (e) {
      onError(e);
    }
  };

  if (!status) return null;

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
            {status.managed && (
              <button className="btn btn-small" disabled={busy !== null} onClick={remove}>
                {busy === "remove" ? "Menghapus..." : "Hapus"}
              </button>
            )}
          </div>
          <small className="field-hint mono remote-path">{status.path}</small>
          <small className="field-hint">
            Menjalankan tunnel dari tombol menyusul. Untuk sementara jalankan perintah ini di terminal, lalu salin alamat
            https://....trycloudflare.com yang muncul ke Host publik di bawah.
          </small>
          <div className="remote-secret">
            <code className="mono remote-value">{command}</code>
            <button className="btn btn-small" onClick={copy}>
              {copied ? "Tersalin" : "Salin"}
            </button>
          </div>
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
