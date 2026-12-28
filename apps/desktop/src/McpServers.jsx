import { useEffect, useState } from "react";
import { api } from "./api";

const EXAMPLE = `{
  "mcpServers": {
    "blender": {
      "command": "uv",
      "args": ["run", "--directory", "~/blender_mcp/mcp", "blender-mcp"]
    }
  }
}`;

/** Server MCP lain yang tool-nya diteruskan ke AI. Mati secara bawaan. */
export default function McpServers({ onError }) {
  const [servers, setServers] = useState(null);
  const [text, setText] = useState("");
  const [tests, setTests] = useState({}); // nama -> { busy, tools, error }
  const [ask, setAsk] = useState(""); // aksi yang menunggu klik kedua

  const load = () => api.mcp_servers_list().then(setServers).catch(onError);
  useEffect(() => {
    load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const run = (job) => job.then(load).catch(onError);
  const update = (s, patch) => {
    const { name, local, remote, disabled } = { ...s, ...patch };
    run(api.mcp_server_update({ name, local, remote, disabled }));
  };
  // Menyalakan izin dan menghapus butuh klik kedua.
  const confirmed = (key, job) => {
    if (ask !== key) return setAsk(key);
    setAsk("");
    job();
  };
  const allow = (s, key, on) => (on ? confirmed(`${s.name}:${key}`, () => update(s, { [key]: true })) : update(s, { [key]: false }));
  const test = async (name) => {
    setTests((t) => ({ ...t, [name]: { busy: true } }));
    try {
      const tools = await api.mcp_server_test({ name });
      setTests((t) => ({ ...t, [name]: { tools } }));
    } catch (e) {
      setTests((t) => ({ ...t, [name]: { error: String(e) } }));
    }
  };
  const login = async (name) => {
    setTests((t) => ({ ...t, [name]: { busy: true, note: "Selesaikan login di browser…" } }));
    try {
      await api.mcp_server_login({ name });
      setTests((t) => ({ ...t, [name]: { note: "Berhasil masuk." } }));
      load();
    } catch (e) {
      setTests((t) => ({ ...t, [name]: { error: String(e) } }));
    }
  };
  const add = () => run(api.mcp_servers_import({ text }).then(() => setText("")));

  if (!servers) return null;
  return (
    <>
      <section>
        <h2>Tambah server</h2>
        <p className="field-hint">Tempel konfigurasi "mcpServers" dari dokumentasi server MCP. Server lokal pakai "command"; server internet pakai "url" (https). Tes koneksi menjalankan perintah atau menghubungi alamatnya.</p>
        <textarea rows={9} style={{ width: "100%", fontFamily: "monospace" }} value={text} placeholder={EXAMPLE} onChange={(e) => setText(e.target.value)} />
        <button className="btn btn-primary" disabled={!text.trim()} onClick={add}>Tambah</button>
      </section>

      {servers.map((s) => {
        const t = tests[s.name] || {};
        return (
          <section key={s.name}>
            <h2>{s.name}</h2>
            <p className="field-hint">{s.url || [s.command, ...s.args].join(" ")}</p>
            <label className="settings-check">
              <input type="checkbox" checked={s.local} onChange={(e) => allow(s, "local", e.target.checked)} />
              Izinkan AI di komputer ini
            </label>
            {ask === `${s.name}:local` && <p className="field-hint">Tool server ini bisa mengubah file atau menjalankan kode. Centang sekali lagi untuk mengizinkan.</p>}
            <label className="settings-check">
              <input type="checkbox" checked={s.remote} onChange={(e) => allow(s, "remote", e.target.checked)} />
              Izinkan AI jarak jauh (web / HTTPS)
            </label>
            {ask === `${s.name}:remote` && <p className="field-hint">Tool server ini bisa mengubah file atau menjalankan kode. Centang sekali lagi untuk mengizinkan.</p>}
            <p>
              <button className="btn btn-small" disabled={t.busy} onClick={() => test(s.name)}>{t.busy ? "Menghubungkan…" : "Tes koneksi"}</button>{" "}
              {s.url && (
                <>
                  <button className="btn btn-small" disabled={t.busy} onClick={() => login(s.name)}>{s.loggedIn ? "Masuk ulang" : "Masuk"}</button>{" "}
                </>
              )}
              <button className="btn btn-small btn-danger" onClick={() => confirmed(`${s.name}:hapus`, () => run(api.mcp_server_remove({ name: s.name })))}>
                {ask === `${s.name}:hapus` ? "Klik lagi untuk menghapus" : "Hapus"}
              </button>
            </p>
            {t.note && <p className="field-hint">{t.note}</p>}
            {t.error && <p className="field-hint">Gagal: {t.error}</p>}
            {t.tools && <p className="field-hint">Tersambung, {t.tools.length} tool. Hilangkan centang untuk mematikan.</p>}
            {t.tools?.map((tool) => (
              <label className="settings-check" key={tool.name}>
                <input
                  type="checkbox"
                  checked={!s.disabled.includes(tool.name)}
                  onChange={(e) => update(s, { disabled: e.target.checked ? s.disabled.filter((n) => n !== tool.name) : [...s.disabled, tool.name] })}
                />
                {tool.name}
              </label>
            ))}
          </section>
        );
      })}
    </>
  );
}
