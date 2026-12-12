import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import Icon from "./icons";

const GAP = 14; // jarak panel dari tepi kanvas
const SNAP = 44; // jangkauan magnet; makin dekat tepi, tarikan makin kuat (tanpa lompatan)
const HEAD = 48; // tinggi header (tinggi panel saat dilipat)
const KEY = "flow12.panel.";

const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), Math.max(lo, hi));

function load(id) {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY + id));
    if (raw && typeof raw === "object") return raw;
  } catch {
    /* abaikan: penyimpanan tidak tersedia */
  }
  return null;
}

/**
 * Status satu panel mengambang: posisi, ukuran, sisi yang ditempeli, dan lipatan.
 * Disimpan di localStorage supaya panel kembali ke tempat terakhir saat aplikasi dibuka lagi.
 * Dipegang oleh pemanggil agar bisa diperintah dari luar (command palette, shortcut).
 */
export function usePanel(id, def) {
  const [st, setSt] = useState(() => {
    const saved = load(id);
    return {
      placed: Boolean(saved),
      x: GAP,
      y: def.y ?? GAP,
      w: def.w,
      h: def.h,
      dock: def.dock ?? null,
      collapsed: false,
      ...saved,
    };
  });

  useEffect(() => {
    if (!st.placed) return;
    try {
      const { placed, ...rest } = st; // eslint-disable-line no-unused-vars
      localStorage.setItem(KEY + id, JSON.stringify(rest));
    } catch {
      /* abaikan */
    }
  }, [id, st]);

  const patch = useCallback((p) => setSt((s) => ({ ...s, ...p })), []);
  const dockTo = useCallback((side) => setSt((s) => ({ ...s, placed: true, dock: side, collapsed: false })), []);
  const reset = useCallback(
    () =>
      setSt({
        placed: false,
        x: GAP,
        y: def.y ?? GAP,
        w: def.w,
        h: def.h,
        dock: def.dock ?? null,
        collapsed: false,
      }),
    [def.dock, def.h, def.w, def.y],
  );
  return { st, patch, dockTo, reset };
}

const HANDLES = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];

/**
 * Panel mengambang: seret lewat header, ubah ukuran dari semua sisi, nge-snap ke tepi
 * kanvas (dengan garis pemandu), dan bisa dilipat. `bounds` adalah elemen kanvas.
 */
export default function FloatingPanel({
  id,
  panel,
  bounds,
  title,
  subtitle,
  icon,
  tone = "accent",
  onClose,
  onSettle,
  onFocus,
  zIndex = 5,
  minWidth = 240,
  minHeight = 180,
  children,
  footer,
}) {
  const { st, patch } = panel;
  const [B, setB] = useState(null);
  const [live, setLive] = useState(null); // geometri sementara saat drag/resize
  const [guides, setGuides] = useState(null);
  const drag = useRef(null);
  const geoRef = useRef(null);

  useLayoutEffect(() => {
    if (!bounds) return undefined;
    const measure = () => setB({ w: bounds.clientWidth, h: bounds.clientHeight });
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(bounds);
    return () => ro.disconnect();
  }, [bounds]);

  // Penempatan awal (atau setelah reset), baru bisa dihitung kalau ukuran kanvas sudah diketahui.
  useEffect(() => {
    if (!B || st.placed) return;
    const w = clamp(st.w, minWidth, B.w - GAP * 2);
    const h = clamp(st.h, minHeight, B.h - GAP * 2);
    patch({ placed: true, w, h, x: st.dock === "right" ? B.w - GAP - w : GAP, y: clamp(st.y, GAP, B.h - h - GAP) });
  }, [B, st.placed]); // eslint-disable-line react-hooks/exhaustive-deps

  // Pemberitahuan ke induk setiap kali panel selesai berpindah/berubah ukuran.
  const settleKey = `${st.x}|${st.y}|${st.w}|${st.h}|${st.dock}|${st.collapsed}|${st.placed}`;
  useEffect(() => {
    if (st.placed) onSettle?.(id);
  }, [settleKey]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!B || !st.placed) return null;

  const w = clamp(live?.w ?? st.w, minWidth, B.w - GAP * 2);
  const h = st.collapsed ? HEAD : clamp(live?.h ?? st.h, minHeight, B.h - GAP * 2);
  let x = live ? live.x : st.dock === "left" ? GAP : st.dock === "right" ? B.w - w - GAP : st.x;
  let y = live ? live.y : st.y;
  x = clamp(x, GAP, B.w - w - GAP);
  y = clamp(y, GAP, B.h - h - GAP);
  geoRef.current = { x, y, w, h };

  const dockOf = (gx, gw) => (gx <= GAP + 1 ? "left" : gx + gw >= B.w - GAP - 1 ? "right" : null);

  /* ---------- Drag ---------- */
  const onHeadDown = (e) => {
    if (e.button !== 0 || e.target.closest("button")) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    onFocus?.(id);
    drag.current = { kind: "move", sx: e.clientX, sy: e.clientY, start: { ...geoRef.current }, moved: false };
  };
  const onHeadMove = (e) => {
    const d = drag.current;
    if (!d || d.kind !== "move") return;
    const dx = e.clientX - d.sx;
    const dy = e.clientY - d.sy;
    if (!d.moved && Math.hypot(dx, dy) < 4) return;
    d.moved = true;
    const { w: gw, h: gh } = d.start;
    const rawX = clamp(d.start.x + dx, GAP, B.w - gw - GAP);
    const rawY = clamp(d.start.y + dy, GAP, B.h - gh - GAP);
    const g = {};
    // Tarikan magnet kuadratik: di tepi jangkauan hampir tak terasa, mendekati tepi makin menempel.
    const magnet = (v, target) => {
      const off = v - target;
      const a = Math.abs(off);
      if (a >= SNAP) return { v, a };
      const k = a / SNAP;
      return { v: target + off * k * k, a };
    };
    const axis = (raw, size, max, flagLo, flagHi) => {
      const lo = magnet(raw, GAP);
      const hi = magnet(raw + size, max - GAP);
      let shown = raw;
      let final = raw;
      if (lo.a < SNAP && lo.a <= hi.a) {
        shown = lo.v;
        if (lo.a < SNAP * 0.6) final = GAP;
        if (lo.a < SNAP * 0.5) g[flagLo] = true;
      } else if (hi.a < SNAP) {
        shown = hi.v - size;
        if (hi.a < SNAP * 0.6) final = max - GAP - size;
        if (hi.a < SNAP * 0.5) g[flagHi] = true;
      }
      return { shown, final: final === raw && shown !== raw ? raw : final };
    };
    const ax = axis(rawX, gw, B.w, "l", "r");
    const ay = axis(rawY, gh, B.h, "t", "b");
    d.final = { x: ax.final, y: ay.final, w: gw, h: gh };
    setGuides(g);
    setLive({ x: ax.shown, y: ay.shown, w: gw, h: gh, move: true });
  };
  const endInteraction = (e) => {
    const d = drag.current;
    drag.current = null;
    try {
      e.currentTarget.releasePointerCapture?.(e.pointerId);
    } catch {
      /* sudah terlepas */
    }
    if (d?.moved) {
      const g = d.final ?? geoRef.current;
      patch({
        x: g.x,
        y: g.y,
        w: g.w,
        ...(st.collapsed ? {} : { h: g.h }),
        dock: dockOf(g.x, g.w),
      });
    }
    setLive(null);
    setGuides(null);
  };

  /* ---------- Resize ---------- */
  const onHandleDown = (e) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    onFocus?.(id);
    drag.current = {
      kind: "resize",
      dir: e.currentTarget.dataset.dir,
      sx: e.clientX,
      sy: e.clientY,
      start: { ...geoRef.current },
      moved: false,
    };
  };
  const onHandleMove = (e) => {
    const d = drag.current;
    if (!d || d.kind !== "resize") return;
    d.moved = true;
    const dx = e.clientX - d.sx;
    const dy = e.clientY - d.sy;
    const s = d.start;
    let { x: nx, y: ny, w: nw, h: nh } = s;
    if (d.dir.includes("e")) nw = clamp(s.w + dx, minWidth, B.w - GAP - s.x);
    if (d.dir.includes("w")) {
      nw = clamp(s.w - dx, minWidth, s.x + s.w - GAP);
      nx = s.x + s.w - nw;
    }
    if (d.dir.includes("s")) nh = clamp(s.h + dy, minHeight, B.h - GAP - s.y);
    if (d.dir.includes("n")) {
      nh = clamp(s.h - dy, minHeight, s.y + s.h - GAP);
      ny = s.y + s.h - nh;
    }
    setLive({ x: nx, y: ny, w: nw, h: nh });
  };

  const toggleCollapse = () => patch({ collapsed: !st.collapsed });
  const style = { left: x, top: y, width: w, height: h, zIndex };

  return (
    <>
      {guides && (
        <div className="snap-guides" aria-hidden="true" style={{ zIndex: zIndex - 1 }}>
          {guides.l && <i className="g g-l" />}
          {guides.r && <i className="g g-r" />}
          {guides.t && <i className="g g-t" />}
          {guides.b && <i className="g g-b" />}
        </div>
      )}
      <section
        className={`fpanel tone-${tone} ${live ? "is-live" : ""} ${live?.move ? "is-moving" : ""} ${st.collapsed ? "is-collapsed" : ""} ${st.dock ? `is-docked-${st.dock}` : ""}`}
        style={style}
        data-avoid="panel"
        data-panel={id}
        aria-label={title}
        tabIndex={-1}
        onPointerDownCapture={() => onFocus?.(id)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && !e.defaultPrevented) {
            e.stopPropagation();
            onClose?.();
          }
        }}
      >
        <header
          className="fp-head"
          onPointerDown={onHeadDown}
          onPointerMove={onHeadMove}
          onPointerUp={endInteraction}
          onPointerCancel={endInteraction}
          onDoubleClick={(e) => {
            if (!e.target.closest("button")) toggleCollapse();
          }}
        >
          {icon && (
            <span className="fp-icon">
              <Icon name={icon} size={17} />
            </span>
          )}
          <div className="fp-titles">
            <span className="fp-title">{title}</span>
            {subtitle && <span className="fp-sub">{subtitle}</span>}
          </div>
          <button className="icon-btn icon-btn-sm" onClick={toggleCollapse} title={st.collapsed ? "Buka lipatan" : "Lipat panel"} aria-label={st.collapsed ? "Buka lipatan" : "Lipat panel"}>
            <Icon name={st.collapsed ? "chevronDown" : "chevronUp"} size={15} />
          </button>
          <button className="icon-btn icon-btn-sm" onClick={onClose} title="Tutup panel (Esc)" aria-label="Tutup panel">
            <Icon name="x" size={15} />
          </button>
        </header>

        {!st.collapsed && (
          <>
            <div className="fp-body">{children}</div>
            {footer && <footer className="fp-foot">{footer}</footer>}
            {HANDLES.map((dir) => (
              <span
                key={dir}
                className={`fp-handle h-${dir}`}
                data-dir={dir}
                onPointerDown={onHandleDown}
                onPointerMove={onHandleMove}
                onPointerUp={(e) => {
                  const d = drag.current;
                  drag.current = null;
                  try {
                    e.currentTarget.releasePointerCapture?.(e.pointerId);
                  } catch {
                    /* sudah terlepas */
                  }
                  if (d?.moved) {
                    const g = geoRef.current;
                    patch({ x: g.x, y: g.y, w: g.w, h: g.h, dock: dockOf(g.x, g.w) });
                  }
                  setLive(null);
                }}
                onPointerCancel={() => {
                  drag.current = null;
                  setLive(null);
                }}
              />
            ))}
          </>
        )}
      </section>
    </>
  );
}
