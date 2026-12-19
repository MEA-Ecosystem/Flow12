import { useCallback, useEffect, useState } from "react";
import { api } from "./api";
import { tunnelLine } from "./Cloudflared";
import "./tailscale.css";

const OPERATOR_COMMAND = "sudo tailscale set --operator=$USER";
const OPERATOR_HINT = "--operator";
const LINUX_INSTALL = "curl -fsSL https://tailscale.com/install.sh | sh";

const INSTALL_STEPS = {
  linux: "Pasang lewat terminal dengan perintah resmi Tailscale di bawah (nanti diminta kata sandi sudo). Kalau belum punya akun, daftar dulu di browser; akun gratis cukup.",
  macos: "Unduh dan pasang aplikasi Tailscale dari halaman unduhan (atau App Store), lalu buka aplikasinya.",
  windows: "Unduh installer Windows dari halaman unduhan dan jalankan (butuh izin administrator), lalu buka Tailscale.",
};

const urlIn = (text) => text?.match(/https:\/\/[^\s]*tailscale\.com[^\s]*/)?.[0]?.replace(/[.,)]+$/, "") ?? null;

/**
 * Tunnel lewat Tailscale Funnel (mode Normal): alamat tetap *.ts.net, tanpa token.
 * Flow12 tidak memasang Tailscale (butuh hak administrator); ia mendeteksi,
 * membantu login, dan menyalakan/mematikan Funnel ke port MCP.
 */
export default function TailscalePanel({ onError, view, run, onAccess = () => {} }) {
  const [status, setStatus] = useState(null);
  const [busy, setBusy] = useState(null);
  const [loginUrl, setLoginUrl] = useState(null);
  const [ask, setAsk] = useState(false);
  const [copied, setCopied] = useState(null);
  const [forceOp, setForceOp] = useState(false); // login/Funnel ditolak karena izin operator belum ada
  const [grantMsg, setGrantMsg] = useState(null);
  const [kept, setKept] = useState(null); // pesan gagal terakhir, ditahan selama dicoba ulang

  const wanted = view.named_tunnel;
  const line = tunnelLine(view, wanted, "Tailscale");
  const failure = line.tone === "fail" ? view.tunnel_state?.message : null;
  useEffect(() => {
    if (failure) setKept(failure);
    else if (!wanted || line.tone === "on") setKept(null);
  }, [failure, wanted, line.tone]);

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
      if (String(e).includes(OPERATOR_HINT)) setForceOp(true);
      else onError(e);
    } finally {
      setBusy(null);
    }
  };
  const grant = async () => {
    setBusy("grant");
    setGrantMsg(null);
    try {
      await api.tailscale_grant_operator();
      setForceOp(false);
      await refresh();
    } catch (e) {
      setGrantMsg(String(e));
    } finally {
      setBusy(null);
    }
  };
  const setWanted = (enabled) => run(api.remote_set_named_tunnel({ enabled }));

  if (!status) return <small className="field-hint">Memeriksa Tailscale...</small>;

  const shownFailure = failure ?? (wanted && line.tone !== "on" ? kept : null);
  const shownLine = shownFailure ? { tone: "fail", text: `${shownFailure}. Mencoba lagi otomatis.` } : line;
  const failureUrl = urlIn(shownFailure);
  const needsOperator = shownFailure?.includes("tailscale set --operator");
  const isLinux = status.os === "linux";
  const needOp = isLinux && status.installed && status.state !== "daemon_down" && (status.operator_ok === false || forceOp || needsOperator);
  const stage = !status.installed || status.state === "daemon_down" || status.state === "unknown" ? 0 : needOp ? 1 : status.state === "running" ? 3 : 2;
  const stepNames = isLinux ? ["Pasang", "Izin", "Masuk", "Nyalakan"] : ["Pasang", null, "Masuk", "Nyalakan"];
  const stepper = (
    <ol className="ts-steps" aria-label="Langkah menyambungkan Tailscale">
      {stepNames.map((name, i) =>
        name ? (
          <li key={name} className={i < stage || (i === 3 && wanted && line.tone === "on") ? "is-done" : i === stage ? "is-now" : ""}>
            {i < stage ? "✓ " : ""}
            {name}
          </li>
        ) : null,
      )}
    </ol>
  );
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
  } else if (needOp) {
    const account = status.user ?? "akunmu";
    body = (
      <>
        <small className="field-hint">
          Tailscale terpasang. Satu langkah sekali saja: izinkan akun Linux-mu mengendalikan Tailscale, supaya Flow12 tidak
          perlu sudo setiap kali.
        </small>
        <div className="remote-box" role="group" aria-label="Beri izin Flow12">
          <strong>Beri izin Flow12</strong>
          <span>
            Flow12 akan menjalankan perintah di bawah. Dialog kata sandi sistem akan muncul, dan Flow12 tidak melihat
            kata sandimu.
          </span>
          <span className="remote-value-plain mono">tailscale set --operator={account}</span>
          {grantMsg && <small className="field-hint ts-warn">{grantMsg}. Kamu juga bisa menjalankannya sendiri di terminal.</small>}
          <div className="remote-secret">
            <button className="btn btn-small" disabled={busy !== null} onClick={grant}>
              {busy === "grant" ? "Menunggu kata sandi..." : "Beri izin"}
            </button>
            {copyButton(OPERATOR_COMMAND, "Salin untuk terminal")}
            {checkButton}
          </div>
        </div>
      </>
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
          {isLinux ? "Izin sudah diberikan. " : ""}Klik tombol di bawah; halaman login terbuka di browser.
        </small>
        {loginUrl && (
          <small className="field-hint">
            Selesaikan login di browser, lalu klik Periksa lagi. Kalau halaman tidak terbuka,{" "}
            <button className="btn btn-small" onClick={() => open(loginUrl)}>
              buka tautan login
            </button>{" "}
            atau{" "}
            {copyButton(loginUrl, "salin tautan")}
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
        <div className={`remote-state remote-state-${shownLine.tone}`} role="status">
          <span className="remote-dot" />
          {shownLine.text}
        </div>
        {shownFailure && (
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
          <>
            <div className="remote-secret">
              <button className="btn btn-small" onClick={() => run(api.remote_restart_tunnel())}>
                Nyalakan ulang
              </button>
              <button className="btn btn-small" onClick={() => setWanted(false)}>
                Matikan
              </button>
            </div>
            {line.tone === "on" && (
              <>
                <small className="field-hint">Tunnel sudah hidup. Langkah terakhir: salin URL dan token ke AI-mu.</small>
                <div className="remote-secret">
                  <button className="btn btn-small" onClick={onAccess}>
                    Lihat URL &amp; token
                  </button>
                </div>
              </>
            )}
          </>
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
      {stepper}
      {body}
    </div>
  );
}
