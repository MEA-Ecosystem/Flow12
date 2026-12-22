import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api";
import Icon from "./icons";

// xterm.js cukup besar; baru dimuat saat terminal pertama kali dibuka.
const TermView = lazy(() => import("./Terminal"));

// Panel terminal ala VSCode di bagian bawah aplikasi. Tidak terikat ke
// workflow mana pun. Sesinya milik daemon: menyembunyikan panel atau menutup
// aplikasi tidak mematikan shell, hanya tombol x pada tab yang mematikannya.

const HEIGHT_KEY = "flow12.term.h";
const HEIGHT_DEFAULT = 280;
const HEIGHT_MIN = 140;
const BOOT_SIZE = { cols: 80, rows: 24 }; // ukuran awal; TermView langsung menyesuaikan

function loadHeight() {
  try {
    const h = Number(localStorage.getItem(HEIGHT_KEY));
    if (h >= HEIGHT_MIN) return h;
  } catch {
    /* penyimpanan tidak tersedia */
  }
  return HEIGHT_DEFAULT;
}

const maxHeight = () => Math.max(HEIGHT_MIN, Math.round(window.innerHeight * 0.7));
const errText = (e) => (typeof e === "string" ? e : e?.message ?? String(e));

function problemText(e) {
  const msg = errText(e);
  if (msg === "daemon_lama") {
    return "Daemon masih versi lama dan belum mendukung terminal. Matikan lalu nyalakan lagi daemon (tombol Daemon di sisi kiri), lalu coba lagi.";
  }
  return msg;
}

const SYNC_MS = 2500;
const NEW_TAB_GRACE_MS = 5000; // tab yang baru dibuat belum tentu sudah ada di daftar daemon

const toTab = (info) => ({
  born: Date.now(),
  id: info.id,
  title: info.title,
  origin: info.origin,
  // null = masih berjalan; angka = kode keluar; -1 = terputus
  endedCode: info.running ? null : info.exit_code ?? -1,
});

export default function TerminalPanel({ open, onClose, theme }) {
  const [tabs, setTabs] = useState([]);
  const [active, setActive] = useState(null);
  const [loading, setLoading] = useState(false);
  const [problem, setProblem] = useState(null);
  const [height, setHeight] = useState(loadHeight);
  const booted = useRef(false);
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const activeRef = useRef(active);
  activeRef.current = active;
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  // Pertama kali dibuka: pakai sesi yang sudah hidup di daemon (UI dibuka
  // ulang), atau buat satu kalau belum ada.
  const boot = useCallback(async () => {
    booted.current = true;
    setLoading(true);
    setProblem(null);
    try {
      let list = await api.term_list();
      if (list.length === 0) list = [await api.term_create({ cwd: null, ...BOOT_SIZE })];
      setTabs(list.map(toTab));
      setActive(list[0].id);
    } catch (e) {
      booted.current = false;
      setProblem(problemText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (open && !booted.current) boot();
  }, [open, boot]);

  // Sesi dibuat atau ditutup dari luar panel (AI lewat MCP): ikuti daftar daemon.
  useEffect(() => {
    if (!open) return undefined;
    let alive = true;
    const sync = async () => {
      try {
        const list = await api.term_list();
        if (!alive) return;
        const ids = new Set(list.map((i) => i.id));
        setTabs((all) => {
          const known = new Set(all.map((t) => t.id));
          const added = list.filter((i) => !known.has(i.id)).map(toTab);
          const kept = all.filter((t) => ids.has(t.id) || Date.now() - t.born < NEW_TAB_GRACE_MS);
          return added.length === 0 && kept.length === all.length ? all : [...kept, ...added];
        });
      } catch {
        /* daemon mati atau lama: tab yang ada tetap apa adanya */
      }
    };
    const timer = setInterval(sync, SYNC_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [open]);

  // Tab aktif hilang (ditutup dari luar): pindah ke yang lain; kalau habis, tutup panel.
  useEffect(() => {
    if (!booted.current || loading) return;
    if (tabs.length === 0) {
      booted.current = false;
      closeRef.current();
    } else if (active && !tabs.some((t) => t.id === active)) {
      setActive(tabs[0].id);
    }
  }, [tabs, active, loading]);

  const addTab = async () => {
    setProblem(null);
    try {
      const info = await api.term_create({ cwd: null, ...BOOT_SIZE });
      setTabs((all) => [...all, toTab(info)]);
      setActive(info.id);
    } catch (e) {
      setProblem(problemText(e));
    }
  };

  const closeTab = useCallback((id) => {
    api.term_kill({ id }).catch(() => {});
    const all = tabsRef.current;
    const idx = all.findIndex((t) => t.id === id);
    const rest = all.filter((t) => t.id !== id);
    setTabs(rest);
    if (activeRef.current === id) setActive(rest[Math.min(idx, rest.length - 1)]?.id ?? null);
    if (rest.length === 0) {
      booted.current = false; // dibuka lagi = terminal baru
      closeRef.current();
    }
  }, []);

  const markEnded = useCallback((id, code) => {
    setTabs((all) => all.map((t) => (t.id === id ? { ...t, endedCode: code } : t)));
  }, []);

  // `exit` yang normal menutup tab seperti di VSCode; kegagalan dibiarkan terbaca.
  const onExit = useCallback(
    (id, code) => {
      if (code === 0) setTimeout(() => closeTab(id), 350);
      else markEnded(id, code);
    },
    [closeTab, markEnded],
  );
  const onLost = useCallback((id) => markEnded(id, -1), [markEnded]);

  const startResize = (e) => {
    e.preventDefault();
    document.body.classList.add("resizing");
    const startY = e.clientY;
    const startH = height;
    let latest = startH;
    const onMove = (ev) => {
      latest = Math.min(Math.max(startH + (startY - ev.clientY), HEIGHT_MIN), maxHeight());
      setHeight(latest);
    };
    const onUp = () => {
      document.body.classList.remove("resizing");
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      try {
        localStorage.setItem(HEIGHT_KEY, String(latest));
      } catch {
        /* abaikan */
      }
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  const label = (t, i) => {
    const n = tabs.slice(0, i).filter((x) => x.title === t.title).length;
    return n ? `${t.title} ${n + 1}` : t.title;
  };

  return (
    <section className={`term-panel ${open ? "" : "is-hidden"}`} style={{ height: Math.min(height, maxHeight()) }} aria-label="Terminal">
      <div className="term-grip" onPointerDown={startResize} title="Seret untuk mengubah tinggi" />
      <header className="term-head">
        <div className="term-tabs" role="tablist">
          {tabs.map((t, i) => (
            <div key={t.id} className={`term-tab ${t.id === active ? "is-active" : ""} ${t.endedCode !== null ? "is-ended" : ""}`}>
              <button className="term-tab-main" role="tab" aria-selected={t.id === active} onClick={() => setActive(t.id)}>
                <Icon name="terminal" size={14} />
                <span>{label(t, i)}</span>
                {t.origin === "mcp" && <span className="term-badge" title="Dibuat oleh AI lewat MCP">AI</span>}
                {t.endedCode !== null && <span className="term-ended">{t.endedCode === -1 ? "terputus" : `selesai (${t.endedCode})`}</span>}
              </button>
              <button className="term-tab-x" onClick={() => closeTab(t.id)} title="Tutup terminal" aria-label="Tutup terminal">
                <Icon name="x" size={13} />
              </button>
            </div>
          ))}
          <button className="icon-btn icon-btn-sm" onClick={addTab} title="Terminal baru" aria-label="Terminal baru">
            <Icon name="plus" size={15} strokeWidth={2.2} />
          </button>
        </div>
        <span className="spacer" />
        <button className="icon-btn icon-btn-sm" onClick={onClose} title="Sembunyikan panel (Ctrl+`)" aria-label="Sembunyikan panel terminal">
          <Icon name="chevronDown" size={16} />
        </button>
      </header>

      <div className="term-body">
        {problem && tabs.length > 0 && (
          <div className="term-banner" role="alert">
            <span>{problem}</span>
            <button className="icon-btn icon-btn-sm" onClick={() => setProblem(null)} aria-label="Tutup pesan">
              <Icon name="x" size={13} />
            </button>
          </div>
        )}
        {tabs.map((t) => (
          <div key={t.id} className={`term-pane ${t.id === active ? "is-active" : ""}`}>
            <Suspense fallback={null}>
              <TermView id={t.id} daemonAnswers={t.origin === "mcp" && /^(pwsh|powershell)$/i.test(t.title)} visible={open && t.id === active} theme={theme} onExit={onExit} onLost={onLost} />
            </Suspense>
          </div>
        ))}
        {tabs.length === 0 && (
          <div className="term-empty">
            {loading && <span>Menyalakan terminal…</span>}
            {!loading && problem && (
              <>
                <p>{problem}</p>
                <button className="btn btn-small" onClick={boot}>
                  Coba lagi
                </button>
              </>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
