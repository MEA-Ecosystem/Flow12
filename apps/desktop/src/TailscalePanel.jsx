import { useCallback, useEffect, useState } from "react";
import { api } from "./api";
import { tunnelLine } from "./Cloudflared";

const OPERATOR_COMMAND = "sudo tailscale set --operator=$USER";
const LINUX_INSTALL = "curl -fsSL https://tailscale.com/install.sh | sh";

const INSTALL_STEPS = {
  linux: "Pasang lewat terminal dengan perintah resmi Tailscale di bawah (nanti diminta kata sandi sudo), lalu jalankan `sudo tailscale up` atau buka aplikasinya.",
  macos: "Unduh dan pasang aplikasi Tailscale dari halaman unduhan (atau App Store), lalu buka aplikasinya.",
  windows: "Unduh installer Windows dari halaman unduhan dan jalankan (butuh izin administrator), lalu buka Tailscale.",
};

const urlIn = (text) => text?.match(/https:\/\/[^\s]*tailscale\.com[^\s]*/)?.[0]?.replace(/[.,)]+$/, "") ?? null;

/**
 * Tunnel lewat Tailscale Funnel (mode Normal): alamat tetap *.ts.net, tanpa token.
 * Flow12 tidak memasang Tailscale (butuh hak administrator); ia mendeteksi,
 * membantu login, dan menyalakan/mematikan Funnel ke port MCP.
 */
export default function TailscalePanel({ onError, view, run }) {
  const [status, setStatus] = useState(null);
  const [busy, setBusy] = useState(null);
  const [loginUrl, setLoginUrl] = useState(null);
  const [ask, setAsk] = useState(false);
  const [copied, setCopied] = useState(null);

  const refresh = useCallback(async () => {
    setBusy("check");
    try {
      setStatus(await api.tailscale_status());
    } catch (e) {
      onError(e);
    } finally {
      setBusy(null);
    }
  }, [onError]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  const open = (url) => api.open_tailscale_url({ url }).catch(onError);
  const copy = async (text) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(text);
      setTimeout(() => setCopied(null), 1500);
    } catch (e) {
      onError(e);
    }
  };
  const login = async () => {
    setBusy("login");
    try {
      const result = await api.tailscale_login();
      if (result.url) {
        setLoginUrl(result.url);
        open(result.url);
      } else {
        setLoginUrl(null);
        await refresh();
      }
    } catch (e) {
      onError(e);
    } finally {
      setBusy(null);
    }
  };
  const setWanted = (enabled) => run(api.remote_set_named_tunnel({ enabled }));

  if (!status) return <small className="field-hint">Memeriksa Tailscale...</small>;

  const wanted = view.named_tunnel;
  const line = tunnelLine(view, wanted);
  const failure = line.tone === "fail" ? view.tunnel_state?.message : null;
  const failureUrl = urlIn(failure);
  const needsOperator = failure?.includes("tailscale set --operator");
  const checkButton = (
    <button className="btn btn-small" disabled={busy !== null} onClick={refresh}>
      {busy === "check" ? "Memeriksa..." : "Periksa lagi"}
    </button>
  );
  const copyButton = (text, label) => (
    <button className="btn btn-small" onClick={() => copy(text)}>
      {copied === text ? "Tersalin" : label}
    </button>
  );

  let body;
  if (!status.installed) {
    body = (
      <div className="remote-box" role="group" aria-label="Petunjuk memasang Tailscale">
        <strong>Tailscale belum terpasang</strong>
        <span>{INSTALL_STEPS[status.os] ?? INSTALL_STEPS.linux}</span>
        {status.os === "linux" && (
          <div className="remote-secret">
            <span className="remote-value-plain mono">{LINUX_INSTALL}</span>
            {copyButton(LINUX_INSTALL, "Salin")}
          </div>
        )}
        <small className="field-hint">
          Flow12 tidak memasang Tailscale sendiri karena pemasangannya butuh hak administrator. Akun Tailscale gratis
          cukup. Setelah terpasang, klik Periksa lagi.
        </small>
        <div className="remote-secret">
          <button className="btn btn-small" onClick={() => open(status.download_url)}>
            Buka halaman unduhan Tailscale
          </button>
          {checkButton}
        </div>
      </div>
    );
  } else if (status.state === "daemon_down" || status.state === "unknown") {
    body = (
      <>
        <small className="field-hint">{status.problem ?? "Tailscale belum siap. Buka aplikasi Tailscale lalu periksa lagi."}</small>
        <div className="remote-secret">{checkButton}</div>
      </>
    );
  } else if (status.state === "needs_login" || status.state === "stopped") {
    body = (
      <>
        <small className="field-hint">
          {status.state === "stopped"
            ? "Tailscale terpasang tapi sedang diputus."
            : "Tailscale terpasang tapi belum masuk ke akunmu."}{" "}
          Klik tombol di bawah; halaman login terbuka di browser.
        </small>
        {loginUrl && (
          <small className="field-hint">
            Selesaikan login di browser, lalu klik Periksa lagi. Kalau halaman tidak terbuka,{" "}
            <button className="btn btn-small" onClick={() => open(loginUrl)}>
              buka tautan login
            </button>
            .
          </small>
        )}
        <div className="remote-secret">
          <button className="btn btn-small" disabled={busy !== null} onClick={login}>
            {busy === "login" ? "Membuka login..." : status.state === "stopped" ? "Sambungkan Tailscale" : "Masuk ke Tailscale"}
          </button>
          {checkButton}
        </div>
      </>
    );
  } else {
    body = (
      <>
        <div className="remote-secret">
          <span className="remote-value-plain">
            Terpasang dan masuk{status.host ? ` · alamat tetap: ${status.host}` : ""}
          </span>
          {checkButton}
        </div>
        <div className={`remote-state remote-state-${line.tone}`} role="status">
          <span className="remote-dot" />
          {line.text}
        </div>
        {failure && (
          <div className="remote-secret">
            {needsOperator && copyButton(OPERATOR_COMMAND, "Salin perintah izin")}
            {failureUrl && (
              <button className="btn btn-small" onClick={() => open(failureUrl)}>
                Buka halaman Tailscale
              </button>
            )}
          </div>
        )}
        {ask ? (
          <div className="remote-box" role="alertdialog" aria-label="Konfirmasi menyalakan Funnel">
            <strong>Nyalakan tunnel ke internet?</strong>
            <span>
              Selama menyala, Flow12 di komputer ini bisa dijangkau lewat alamat tetap{" "}
              <b>https://{status.host ?? "mesin-ini.ts.net"}</b> (Tailscale Funnel). Hanya permintaan dengan token yang
              benar yang diterima, dan AI hanya bisa memakai workflow yang kamu centang.
            </span>
            <span>
              Funnel harus diizinkan sekali di akun Tailscale-mu; kalau belum, Flow12 menampilkan tautan untuk
              mengaktifkannya. Konfigurasi Serve/Funnel milik orang lain di port 443 tidak akan ditimpa.
            </span>
            <div className="remote-secret">
              <button
                className="btn btn-small"
                onClick={() => {
                  setAsk(false);
                  setWanted(true);
                }}
              >
                Nyalakan
              </button>
              <button className="btn btn-small" onClick={() => setAsk(false)}>
                Batal
              </button>
            </div>
          </div>
        ) : wanted ? (
          <div className="remote-secret">
            <button className="btn btn-small" onClick={() => run(api.remote_restart_tunnel())}>
              Nyalakan ulang
            </button>
            <button className="btn btn-small" onClick={() => setWanted(false)}>
              Matikan
            </button>
          </div>
        ) : (
          <>
            <div className="remote-secret">
              <button className="btn btn-small" disabled={!view.enabled} onClick={() => setAsk(true)}>
                Nyalakan tunnel
              </button>
            </div>
            {!view.enabled && (
              <small className="field-hint">Aktifkan MCP jarak jauh di atas dulu, baru tunnel bisa dinyalakan.</small>
            )}
          </>
        )}
      </>
    );
  }

  return (
    <div className="field">
      <label className="field-label">Tailscale</label>
      {body}
    </div>
  );
}
