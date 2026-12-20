import { useEffect, useRef, useState } from "react";
import { api } from "./api";

// Dialog persetujuan untuk AI yang memakai terminal lewat MCP. Dipasang di
// akar aplikasi supaya muncul di layar mana pun (bahkan saat panel terminal
// tertutup). Jawabannya dikirim ke daemon, yang membuat AI yang menunggu
// lanjut atau berhenti. Persetujuan hanya bisa datang dari tombol di sini.

const POLL_MS = 1200;

export default function TermApprovals() {
  const [items, setItems] = useState([]);
  const [busy, setBusy] = useState(false);
  const seen = useRef(new Set());

  useEffect(() => {
    let alive = true;
    const tick = async () => {
      try {
        const list = await api.term_approvals();
        if (!alive) return;
        // Ada permintaan baru: munculkan jendela (bisa sedang di tray / terminimalkan).
        if (list.some((a) => !seen.current.has(a.id))) {
          list.forEach((a) => seen.current.add(a.id));
          api.focus_window().catch(() => {});
        }
        if (list.length === 0) seen.current.clear();
        setItems(list);
      } catch {
        /* daemon belum siap: coba lagi di putaran berikutnya */
      }
    };
    tick();
    const timer = setInterval(tick, POLL_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);

  if (items.length === 0) return null;
  const a = items[0];

  const decide = async (allow) => {
    setBusy(true);
    try {
      await api.term_decide({ id: a.id, allow });
    } catch {
      /* sudah kedaluwarsa atau sudah dijawab: daftar disegarkan di bawah */
    }
    setItems((all) => all.filter((x) => x.id !== a.id));
    setBusy(false);
  };

  const typing = a.kind === "send";
  return (
    <div className="overlay approval-overlay" role="alertdialog" aria-modal="true" aria-labelledby="approval-title">
      <div className="modal approval">
        <div className="modal-head">
          <h2 id="approval-title">{typing ? "AI ingin mengetik di terminal" : "AI ingin menjalankan perintah"}</h2>
        </div>
        <div className="approval-body">
          <p className="approval-meta">
            Di terminal <strong>{a.title}</strong> (tab bertanda AI)
            {items.length > 1 && ` · ${items.length - 1} permintaan lagi menunggu`}
          </p>
          <pre className="approval-cmd">{a.text}</pre>
          <p className="approval-note">
            Ini berjalan dengan hak aksesmu dan bisa mengubah atau menghapus file. Periksa dulu sebelum mengizinkan. Permintaan batal sendiri kalau tidak dijawab dalam sekitar 45 detik.
          </p>
        </div>
        <div className="approval-actions">
          {/* Fokus awal di Tolak: Enter yang tidak sengaja tidak menjalankan apa pun. */}
          <button className="btn" onClick={() => decide(false)} disabled={busy} autoFocus>
            Tolak
          </button>
          <button className="btn btn-run" onClick={() => decide(true)} disabled={busy}>
            Izinkan sekali
          </button>
        </div>
      </div>
    </div>
  );
}
