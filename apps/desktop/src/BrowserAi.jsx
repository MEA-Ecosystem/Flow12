import { useEffect, useState } from "react";
import { api } from "./api";

const KEYS = ["Backspace", "Tab", "Enter", "Escape", "Delete", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"];

/** Browser khusus AI: pasang, profil, izin, tampilan langsung, dan ambil alih. */
export default function BrowserAi({ onError }) {
  const [state, setState] = useState(null);
  const [selected, setSelected] = useState("");
  const [view, setView] = useState(null);
  const [takeover, setTakeover] = useState(false);
  const [name, setName] = useState("");
  const [address, setAddress] = useState(null); // null = ikuti alamat halaman
  const [plan, setPlan] = useState(null);
  const [busy, setBusy] = useState("");
  const [ask, setAsk] = useState(""); // aksi yang menunggu klik kedua

  const load = () => api.browser_state().then(setState).catch(onError);
  const profile = state?.profiles.find((p) => p.name === selected) ?? state?.profiles[0];
  const active = profile?.name;

  // Perbarui daftar dan gambar bergantian; putaran berikutnya menunggu yang ini selesai.
  useEffect(() => {
    let stop = false;
    let timer;
    const tick = async () => {
      try {
        const next = await api.browser_state();
        if (stop) return;
        setState(next);
        const current = next.profiles.find((p) => p.name === selected) ?? next.profiles[0];
        const frame = current?.open ? await api.browser_view({ name: current.name }) : null;
        if (!stop) setView(frame);
      } catch {
        // Halaman sedang berpindah atau jendela diminimalkan: coba lagi nanti.
      }
      if (!stop) timer = setTimeout(tick, 600);
    };
    tick();
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [selected]);

  useEffect(() => {
    setView(null);
    setTakeover(false);
    setAddress(null);
    setAsk("");
  }, [selected]);

  const act = (action, on = false, target = active) => api.browser_profile({ name: target, action, on }).then(load).catch(onError);
  const send = (input) => api.browser_input({ name: active, input }).catch(onError);
  const confirmed = (key, job) => {
    if (ask !== key) return setAsk(key);
    setAsk("");
    job();
  };

  const add = () => api.browser_profile({ name, action: "add", on: false }).then(() => { setSelected(name); setName(""); return load(); }).catch(onError);
  const offer = async () => {
    setBusy("Memeriksa ukuran…");
    await api.browser_plan().then(setPlan).catch(onError);
    setBusy("");
  };
  const install = async () => {
    setPlan(null);
    setBusy("Mengunduh dan memasang… ini bisa beberapa menit.");
    await api.browser_install().catch(onError);
    setBusy("");
    load();
  };

  // Posisi klik sebagai pecahan 0..1 dari gambar.
  const point = (e) => {
    const box = e.currentTarget.getBoundingClientRect();
    return { x: (e.clientX - box.left) / box.width, y: (e.clientY - box.top) / box.height };
  };
  const onKeyDown = (e) => {
    if (!takeover || e.ctrlKey || e.metaKey) return; // Ctrl+V ditangani onPaste
    if (e.key.length === 1) send({ kind: "text", text: e.key });
    else if (KEYS.includes(e.key)) send({ kind: "key", key: e.key });
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  if (!state) return null;
  return (
    <>
      {!state.installed && (
        <section>
          <h2>Browser belum ditemukan</h2>
          {plan ? (
            <>
              <p className="field-hint">
                Pasang: {plan.name}<br />
                Unduhan: {plan.bytes ? `${Math.round(plan.bytes / 1e6)} MB` : "ukuran tidak diketahui"}<br />
                Butuh password admin: {plan.needsAdmin ? "ya" : "tidak"}<br />
                Sumber: {plan.url}
              </p>
              <button className="btn btn-small" onClick={() => setPlan(null)}>Batal</button>{" "}
              <button className="btn btn-small btn-primary" onClick={install}>Pasang</button>
            </>
          ) : (
            <button className="btn btn-small btn-primary" disabled={!!busy} onClick={offer}>Pasang browser</button>
          )}
          {busy && <p className="field-hint">{busy}</p>}
        </section>
      )}

      <section>
        <h2>Akun (profil)</h2>
        <p>
          {state.profiles.map((p) => (
            <button key={p.name} className={`btn btn-small${p.name === active ? " btn-primary" : ""}`} style={{ marginRight: 6 }} onClick={() => setSelected(p.name)}>
              {p.name}
            </button>
          ))}
        </p>
        <input value={name} placeholder="nama profil baru, mis. kerja" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name && add()} />{" "}
        <button className="btn btn-small" disabled={!name} onClick={add}>Tambah</button>
      </section>

      {profile && (
        <section>
          <h2>{profile.name}</h2>
          {[["local", "Boleh dipakai AI di komputer ini"], ["remote", "Boleh dipakai AI jarak jauh (web / HTTPS)"]].map(([key, label]) => (
            <label className="settings-check" key={key}>
              <input
                type="checkbox"
                checked={profile[key]}
                onChange={(e) => (e.target.checked ? confirmed(key, () => act(key, true)) : act(key, false))}
              />
              {label}
            </label>
          ))}
          {(ask === "local" || ask === "remote") && <p className="field-hint">AI akan bisa memakai akun yang login di profil ini. Centang sekali lagi untuk mengizinkan.</p>}
          <p>
            {!profile.open && <button className="btn btn-small btn-primary" disabled={!state.installed} onClick={() => act("open")}>Buka browser</button>}{" "}
            <button className="btn btn-small" onClick={() => { setTakeover(false); act("pause", !profile.paused); }}>{profile.paused ? "Lanjutkan AI" : "Jeda AI"}</button>{" "}
            {profile.open && !takeover && <button className="btn btn-small" onClick={() => act("pause", true).then(() => setTakeover(true))}>Ambil alih</button>}{" "}
            {profile.open && <button className="btn btn-small" onClick={() => send({ kind: "front" })}>Jendela asli</button>}{" "}
            {profile.open && <button className="btn btn-small btn-danger" onClick={() => { setTakeover(false); act("stop"); }}>Stop</button>}{" "}
            <button className="btn btn-small btn-danger" onClick={() => confirmed("hapus", () => act("remove"))}>
              {ask === "hapus" ? "Klik lagi: hapus beserta data login" : "Hapus profil"}
            </button>
          </p>
          <p className="field-hint">
            {takeover ? "Kamu mengambil alih. Klik gambar lalu ketik; tekan \"Lanjutkan AI\" kalau sudah selesai."
              : profile.paused ? "AI dijeda."
              : profile.activity ? `Aksi AI terakhir: ${profile.activity}` : "AI belum melakukan apa-apa."}
          </p>

          {view && (
            <>
              <p style={{ display: "flex", gap: 6 }}>
                <button className="btn btn-small" disabled={!takeover} onClick={() => send({ kind: "back" })}>←</button>
                <input
                  style={{ flex: 1 }}
                  disabled={!takeover}
                  value={address ?? view.url}
                  onChange={(e) => setAddress(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key !== "Enter") return;
                    send({ kind: "navigate", url: e.currentTarget.value });
                    setAddress(null);
                  }}
                />
              </p>
              <img
                src={`data:image/jpeg;base64,${view.image}`}
                alt={view.title}
                tabIndex={0}
                draggable={false}
                style={{ width: "100%", display: "block", cursor: takeover ? "crosshair" : "default", border: takeover ? "2px solid var(--c-accent)" : "1px solid var(--c-border)" }}
                onClick={(e) => takeover && send({ kind: "click", ...point(e) })}
                onWheel={(e) => takeover && send({ kind: "scroll", ...point(e), dy: e.deltaY })}
                onKeyDown={onKeyDown}
                onPaste={(e) => takeover && send({ kind: "text", text: e.clipboardData.getData("text") })}
              />
            </>
          )}
        </section>
      )}
    </>
  );
}
