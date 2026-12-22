import { useEffect, useRef, useState } from "react";
import { api, isTauri } from "./api";

const EVERY = 6 * 60 * 60 * 1000;

export default function UpdatePrompt() {
  const [info, setInfo] = useState(null);
  const [step, setStep] = useState("offer"); // offer | downloading | ready | installing
  const [percent, setPercent] = useState(0);
  const [note, setNote] = useState("");
  const busy = useRef(false);

  async function check(manual) {
    if (busy.current) return;
    try {
      const found = await api.update_check();
      if (found) {
        setInfo(found);
        setStep("offer");
        setNote("");
      } else if (manual) setInfo({ none: "Flow12 sudah versi terbaru." });
    } catch (e) {
      // Cek otomatis diam saja kalau sedang offline.
      if (manual) setInfo({ none: `Gagal memeriksa pembaruan: ${e}` });
    }
  }

  useEffect(() => {
    if (!isTauri) return;
    const manual = () => check(true);
    window.addEventListener("flow12:check-update", manual);
    check(false);
    const timer = setInterval(() => check(false), EVERY);
    return () => {
      window.removeEventListener("flow12:check-update", manual);
      clearInterval(timer);
    };
  }, []);

  async function download() {
    busy.current = true;
    setStep("downloading");
    setNote("");
    setPercent(0);
    let unlisten;
    try {
      const { listen } = await import("@tauri-apps/api/event");
      unlisten = await listen("update-progress", (e) => setPercent(e.payload));
      await api.update_download();
      const terminals = await api.term_list().catch(() => []);
      setNote(
        "Daemon akan dimatikan sebentar, jadi workflow yang sedang berjalan akan terhenti." +
          (terminals.length ? ` ${terminals.length} terminal yang terbuka juga akan ditutup.` : ""),
      );
      setStep("ready");
    } catch (e) {
      setNote(`Gagal mengunduh: ${e}`);
      setStep("offer");
      busy.current = false;
    } finally {
      unlisten?.();
    }
  }

  async function install() {
    setStep("installing");
    try {
      await api.update_install();
    } catch (e) {
      setNote(`Gagal memasang: ${e}`);
      setStep("ready");
    }
  }

  function later() {
    busy.current = false;
    setInfo(null);
  }

  if (!info) return null;
  return (
    <div className="update-card" role="dialog" aria-label="Pembaruan">
      {info.none ? (
        <p>{info.none}</p>
      ) : (
        <>
          <strong>Flow12 {info.version} tersedia</strong>
          {step === "offer" && info.notes && <div className="update-notes">{info.notes}</div>}
          {step === "downloading" && (
            <>
              <progress max="100" value={percent} />
              <p>Mengunduh… {percent}%</p>
            </>
          )}
          {step === "ready" && <p>Sudah diunduh. Pasang dan mulai ulang sekarang?</p>}
          {step === "installing" && <p>Memasang…</p>}
          {note && <p className="update-note">{note}</p>}
        </>
      )}
      <div className="update-actions">
        {(info.none || step === "offer" || step === "ready") && (
          <button onClick={later}>{info.none ? "Tutup" : "Nanti"}</button>
        )}
        {!info.none && step === "offer" && <button className="update-go" onClick={download}>Perbarui</button>}
        {step === "ready" && <button className="update-go" onClick={install}>Mulai ulang sekarang</button>}
      </div>
    </div>
  );
}
