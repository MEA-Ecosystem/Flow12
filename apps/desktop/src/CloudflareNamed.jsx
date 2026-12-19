import { useState } from "react";
import { api } from "./api";
import Cloudflared from "./Cloudflared";

/**
 * Tunnel bernama di akun Cloudflare milik user (mode Normal): alamat tetap.
 * User membuat tunnel di dashboard Cloudflare, menempel tokennya di sini, dan
 * mengisi hostname-nya di kolom Host publik. Daemon yang menjalankan
 * cloudflared dengan token itu; token tidak pernah kembali ke tampilan.
 */
export default function CloudflareNamed({ onError, view, run }) {
  const [tokenText, setTokenText] = useState("");
  const [guide, setGuide] = useState(false);
  const [copied, setCopied] = useState(false);

  const saveToken = () =>
    api
      .remote_set_tunnel_token({ token: tokenText })
      .then((next) => {
        setTokenText("");
        return run(Promise.resolve(next));
      })
      .catch(onError);

  const copyTarget = async () => {
    try {
      await navigator.clipboard.writeText(`http://localhost:${view.port}`);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch (e) {
      onError(e);
    }
  };

  const ready = view.has_tunnel_token && Boolean(view.public_host);
  const notReady = !view.has_tunnel_token
    ? "Tempel token tunnel dulu."
    : "Isi Host publik di bawah (hostname yang kamu buat di Cloudflare).";

  const guideButton = (
    <button className="btn btn-small" onClick={() => setGuide((open) => !open)}>
      {guide ? "Tutup petunjuk" : "Cek petunjuk"}
    </button>
  );

  return (
    <>
      <div className="field">
        <label className="field-label">Token tunnel Cloudflare</label>
        {view.has_tunnel_token ? (
          <div className="remote-secret">
            <span className="remote-value-plain">Token tersimpan (disembunyikan)</span>
            <button className="btn btn-small" onClick={() => run(api.remote_set_tunnel_token({ token: "" }))}>
              Hapus
            </button>
            {guideButton}
          </div>
        ) : (
          <div className="remote-row">
            <input
              className="mono remote-grow"
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder="eyJ... (boleh tempel seluruh perintah dari dashboard)"
              value={tokenText}
              onChange={(e) => setTokenText(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && tokenText.trim() && saveToken()}
            />
            <button className="btn btn-small" disabled={!tokenText.trim()} onClick={saveToken}>
              Simpan token
            </button>
            {guideButton}
          </div>
        )}
        <small className="field-hint">
          Token dipakai daemon untuk menjalankan tunnel dan disimpan hanya di komputer ini. Siapa pun yang memegang
          token itu bisa memakai tunnel-mu, jadi jangan dibagikan.
        </small>
      </div>

      {guide && (
        <div className="remote-box" role="dialog" aria-label="Petunjuk membuat tunnel Cloudflare">
          <strong>Membuat tunnel di Cloudflare (sekali saja)</strong>
          <ol className="remote-steps">
            <li>
              Buat akun di dash.cloudflare.com dan pastikan ada <b>domain milikmu yang sudah dipasang di Cloudflare</b>.
              Alamat tetap hanya bisa dibuat di domain sendiri.
            </li>
            <li>
              Buka <b>Zero Trust → Networks → Tunnels → Create a tunnel</b>, pilih <b>Cloudflared</b>, lalu beri nama.
            </li>
            <li>
              Di halaman itu ada perintah pemasangan berisi token panjang (diawali <span className="mono">eyJ</span>).
              Salin, lalu tempel di kolom token di atas. Perintah lengkapnya juga boleh; Flow12 mengambil tokennya
              sendiri. Tidak perlu menjalankan perintah itu di terminal.
            </li>
            <li>
              Di tunnel yang sama, tambahkan <b>Public Hostname</b> (di versi baru bernama{" "}
              <b>Published application routes</b>), misalnya <span className="mono">mcp.domainmu.com</span>. Tujuannya:
              tipe <b>HTTP</b>, URL <span className="mono">localhost:{view.port}</span>.{" "}
              <button className="btn btn-small" onClick={copyTarget}>
                {copied ? "Tersalin" : `Salin http://localhost:${view.port}`}
              </button>
            </li>
            <li>
              Ketik hostname tadi di kolom <b>Host publik</b> di bawah, lalu klik <b>Nyalakan tunnel</b>.
            </li>
            <li>
              Kembali ke menu <b>MCP jarak jauh → URL &amp; token</b>, lalu salin <b>URL konektor</b> dan{" "}
              <b>Token / Kunci API</b>. Di claude.ai: Plugin → Tambahkan → Konektor kustom, tempel URL-nya, pilih metode
              masuk <b>Kunci API</b> (kirim sebagai <b>Authorization: Bearer</b>), tempel token-nya, lalu klik{" "}
              <b>Tambahkan</b>.
            </li>
          </ol>
          <small className="field-hint">
            Nama menu di Cloudflare bisa sedikit berbeda dari di atas. Kalau tunnel gagal: pastikan token tersalin
            lengkap, tujuan tunnel memakai port {view.port} (sama dengan Port lokal), dan domainnya aktif di Cloudflare.
            Kalau kamu mengganti Port lokal, tujuan di dashboard Cloudflare harus ikut diganti.
          </small>
        </div>
      )}

      <Cloudflared
        onError={onError}
        view={view}
        run={run}
        kind="named"
        ready={ready}
        notReady={notReady}
        onFailed={
          <small className="field-hint">
            Tunnel belum tersambung. {guide ? "" : "Buka "}
            {!guide && (
              <button className="btn btn-small" onClick={() => setGuide(true)}>
                petunjuk
              </button>
            )}
            {!guide && " untuk memeriksa langkahnya."}
          </small>
        }
      />
    </>
  );
}
