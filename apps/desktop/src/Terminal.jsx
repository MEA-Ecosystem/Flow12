import { useEffect, useRef } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { api } from "./api";

// Satu komponen = satu sesi terminal di daemon. Sesi hidup di daemon, jadi
// melepas komponen ini (mis. UI ditutup) TIDAK mematikan shell-nya; yang
// mematikan hanya api.term_kill dari TerminalPanel.
//
// Alur: ketikan -> term_write (antrean berurutan) -> daemon -> PTY.
// Output: loop term_read (long-poll) -> term.write.

const FONT = '"JetBrains Mono Variable", ui-monospace, "Cascadia Code", Menlo, Consolas, monospace';
const POLL_WAIT_MS = 1000; // daemon menunggu sampai selama ini kalau belum ada output baru
const WRITE_CHUNK = 64 * 1024; // batas satu kali kirim input (tempel teks besar dipecah)
const MAX_FAILS = 3; // gagal berturut-turut sebelum sesi dianggap terputus
const IS_WINDOWS = /windows/i.test(navigator.userAgent);

const ANSI_DARK = {
  black: "#1c1c1c", red: "#f87171", green: "#4ade80", yellow: "#facc15",
  blue: "#60a5fa", magenta: "#c084fc", cyan: "#22d3ee", white: "#d4d4d4",
  brightBlack: "#6b6b6b", brightRed: "#fca5a5", brightGreen: "#86efac", brightYellow: "#fde047",
  brightBlue: "#93c5fd", brightMagenta: "#d8b4fe", brightCyan: "#67e8f9", brightWhite: "#fafafa",
};
const ANSI_LIGHT = {
  black: "#171717", red: "#b91c1c", green: "#15803d", yellow: "#a16207",
  blue: "#1d4ed8", magenta: "#7e22ce", cyan: "#0e7490", white: "#8c8c8c",
  brightBlack: "#5a5a5a", brightRed: "#dc2626", brightGreen: "#16a34a", brightYellow: "#ca8a04",
  brightBlue: "#2563eb", brightMagenta: "#9333ea", brightCyan: "#0891b2", brightWhite: "#3a3a3a",
};

/** Warna terminal mengikuti variabel tema aplikasi. */
function readTheme() {
  const light = document.documentElement.dataset.theme === "light";
  const css = getComputedStyle(document.documentElement);
  const v = (name, fallback) => css.getPropertyValue(name).trim() || fallback;
  const background = v("--c-surface", light ? "#f5f5f5" : "#0a0a0a");
  return {
    background,
    foreground: v("--c-text-primary", light ? "#171717" : "#fafafa"),
    cursor: v("--c-accent", "#3b82f6"),
    cursorAccent: background,
    selectionBackground: "rgba(59, 130, 246, 0.35)",
    ...(light ? ANSI_LIGHT : ANSI_DARK),
  };
}

function b64ToBytes(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) out[i] = bin.charCodeAt(i);
  return out;
}

/** Panjang potongan <= max yang tidak memotong pasangan surrogate (emoji). */
function safeCut(s, max) {
  let end = Math.min(max, s.length);
  if (end < s.length) {
    const c = s.charCodeAt(end - 1);
    if (c >= 0xd800 && c <= 0xdbff) end -= 1;
  }
  return end;
}

const errText = (e) => (typeof e === "string" ? e : e?.message ?? String(e));
const note = (term, text) => term.write(`\r\n\x1b[2m[${text}]\x1b[0m\r\n`);

export default function TermView({ id, daemonAnswers, visible, theme, onExit, onLost }) {
  const host = useRef(null);
  const inst = useRef({});
  const visibleRef = useRef(visible);
  visibleRef.current = visible;
  const callbacks = useRef({});
  callbacks.current = { onExit, onLost };

  useEffect(() => {
    let alive = true;
    let cleanup = () => {};

    const start = async () => {
      // Ukuran sel dihitung dari font; tunggu font siap supaya tidak meleset.
      try {
        await document.fonts?.load(`13px "JetBrains Mono Variable"`);
      } catch {
        /* pakai font cadangan */
      }
      if (!alive || !host.current) return;

      const term = new Terminal({
        fontFamily: FONT,
        fontSize: 13,
        lineHeight: 1.2,
        cursorBlink: true,
        scrollback: 5000,
        theme: readTheme(),
      });
      const fit = new FitAddon();
      term.loadAddon(fit);
      term.open(host.current);
      inst.current = { term, fit };

      let ended = false;
      const safeFit = () => {
        if (!host.current || host.current.offsetWidth === 0) return; // sedang tersembunyi
        try {
          fit.fit();
        } catch {
          /* ukuran belum siap */
        }
      };
      const sendSize = () => api.term_resize({ id, cols: term.cols, rows: term.rows }).catch(() => {});

      // Input: dikirim berurutan dan digabung. Tanpa antrean, ketikan cepat
      // bisa tiba di daemon dengan urutan terbalik.
      let pending = "";
      let sending = false;
      const flush = async () => {
        if (sending) return;
        sending = true;
        try {
          while (pending && alive && !ended) {
            const end = safeCut(pending, WRITE_CHUNK);
            const data = pending.slice(0, end);
            pending = pending.slice(end);
            try {
              await api.term_write({ id, data });
            } catch {
              /* sesi berakhir: loop pembaca yang melaporkannya */
            }
          }
        } finally {
          sending = false;
        }
      };
      const subs = [
        term.onData((d) => {
          if (ended) return;
          // Posisi kursor untuk PowerShell milik AI sudah dijawab daemon; jawaban
          // kedua dari sini akan terketik sebagai sampah di shell.
          if (daemonAnswers && /^\x1b\[\d+;\d+R$/.test(d)) return;
          pending += d;
          flush();
        }),
        term.onResize(() => sendSize()),
      ];

      term.attachCustomKeyEventHandler((e) => {
        if (e.type !== "keydown") return true;
        const key = e.key.toLowerCase();
        // Ctrl+` dilepas ke aplikasi: buka/tutup panel.
        if ((e.ctrlKey || e.metaKey) && (e.key === "`" || e.code === "Backquote")) return false;
        const copy =
          (e.ctrlKey && e.shiftKey && key === "c") ||
          (e.metaKey && key === "c") ||
          (IS_WINDOWS && e.ctrlKey && !e.shiftKey && key === "c" && term.hasSelection());
        if (copy) {
          e.preventDefault();
          if (term.hasSelection()) navigator.clipboard?.writeText(term.getSelection()).catch(() => {});
          return false;
        }
        // Tempel: biarkan peristiwa paste bawaan yang bekerja (jangan kirim ^V).
        const paste =
          (e.ctrlKey && e.shiftKey && key === "v") || (e.metaKey && key === "v") || (IS_WINDOWS && e.ctrlKey && !e.shiftKey && key === "v");
        if (paste) return false;
        return true;
      });

      const ro = new ResizeObserver(() => requestAnimationFrame(safeFit));
      ro.observe(host.current);

      safeFit();
      if (visibleRef.current) term.focus();
      await sendSize();

      // Output: long-poll ke daemon. Mulai dari 0 supaya sesi yang sudah
      // berjalan (UI dibuka ulang) diputar ulang dari buffer daemon.
      const pump = async () => {
        let since = 0;
        let fails = 0;
        while (alive && !ended) {
          try {
            const r = await api.term_read({ id, since, waitMs: POLL_WAIT_MS });
            if (!alive) return;
            fails = 0;
            if (r.data) term.write(b64ToBytes(r.data));
            since = r.next;
            if (r.exited !== null && r.exited !== undefined) {
              ended = true;
              note(term, `proses selesai, kode ${r.exited}`);
              callbacks.current.onExit?.(id, r.exited);
            }
          } catch (e) {
            if (!alive) return;
            const msg = errText(e);
            fails += 1;
            if (msg === "daemon_lama" || fails >= MAX_FAILS) {
              ended = true;
              note(term, msg === "daemon_lama" ? "daemon versi lama, mulai ulang daemon" : `sesi terputus: ${msg}`);
              callbacks.current.onLost?.(id, msg);
              return;
            }
            await new Promise((ok) => setTimeout(ok, 500));
          }
        }
      };
      pump();

      cleanup = () => {
        ro.disconnect();
        subs.forEach((s) => s.dispose());
        term.dispose();
        inst.current = {};
      };
    };

    start();
    return () => {
      alive = false;
      cleanup();
    };
  }, [id]);

  // Tampil kembali (panel dibuka / pindah tab): ukur ulang dan ambil fokus.
  useEffect(() => {
    if (!visible) return undefined;
    const raf = requestAnimationFrame(() => {
      const { term, fit } = inst.current;
      if (!term) return;
      try {
        fit.fit();
      } catch {
        /* abaikan */
      }
      term.focus();
    });
    return () => cancelAnimationFrame(raf);
  }, [visible]);

  // Ganti tema aplikasi: variabel CSS baru terpasang setelah efek induk selesai.
  useEffect(() => {
    const raf = requestAnimationFrame(() => {
      const { term } = inst.current;
      if (term) term.options.theme = readTheme();
    });
    return () => cancelAnimationFrame(raf);
  }, [theme]);

  return <div className="term-host" ref={host} />;
}
