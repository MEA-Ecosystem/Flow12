import { useState } from "react";
import { api } from "./api";
import Cloudflared from "./Cloudflared";

/**
 * Tunnel bernama di akun Cloudflare milik user (mode Normal): alamat tetap.
 * User membuat tunnel di dashboard Cloudflare, menempel tokennya di sini, dan
 * mengisi hostname-nya di kolom Host publik. Daemon yang menjalankan
 * cloudflared dengan token itu; token tidak pernah kembali ke tampilan.
 */
export default function CloudflareNamed({ onError, view, run, onGuide }) {
  const [tokenText, setTokenText] = useState("");

  const saveToken = () =>
    api
      .remote_set_tunnel_token({ token: tokenText })
      .then((next) => {
        setTokenText("");
        return run(Promise.resolve(next));
      })
      .catch(onError);

  const ready = view.has_tunnel_token && Boolean(view.public_host);
  const notReady = !view.has_tunnel_token
    ? "Tempel token tunnel dulu."
    : "Isi Host publik di bawah (hostname yang kamu buat di Cloudflare).";

  const guideButton = (
    <button className="btn btn-small" onClick={onGuide}>
      Cek petunjuk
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

      <Cloudflared
        onError={onError}
        view={view}
        run={run}
        kind="named"
        ready={ready}
        notReady={notReady}
        onFailed={
          <small className="field-hint">
            Tunnel belum tersambung. <button className="btn btn-small" onClick={onGuide}>Buka petunjuk</button> untuk memeriksa langkahnya.
          </small>
        }
      />
    </>
  );
}
