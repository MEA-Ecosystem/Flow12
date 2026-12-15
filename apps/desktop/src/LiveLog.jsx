import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "./api";
import { buildRows, isOutdatedDaemon, stepSeconds } from "./liveRows";
import Icon from "./icons";

const KEEP = 300; // peristiwa terakhir yang dipegang UI per workflow
const FAST_MS = 400; // ada eksekusi berjalan atau baru ada kegiatan
const IDLE_MS = 1500; // sepi
const RECENT_MS = 15000;
const OUTDATED_MS = 4000; // daemon lama tidak sembuh sendiri: cek sesekali saja

const JAM_MS = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit", second: "2-digit", fractionalSecondDigits: 3 });

/**
 * Polling peristiwa eksekusi dari daemon untuk satu workflow.
 *
 * - `events`: peristiwa workflow ini (maks. KEEP terakhir).
 * - `baseline`: nomor urut terakhir saat pertama tersambung. Eksekusi dengan
 *   nomor di atasnya adalah eksekusi "baru" yang disaksikan sesi ini, dan
 *   hanya itu yang mewarnai kanvas. null selama belum tersambung.
 */
export function useLiveLog(workflowId) {
  const [events, setEvents] = useState([]);
  const [baseline, setBaseline] = useState(null);
  // Kenapa log tidak bisa dibaca: { outdated: true } untuk daemon yang lebih lama
  // dari aplikasi (perlu dimulai ulang), atau { message } untuk error lain.
  const [problem, setProblem] = useState(null);

  useEffect(() => {
    let stopped = false;
    let timer;
    const st = { since: 0, epoch: null, open: new Set(), lastActivity: 0 };
    setEvents([]);
    setBaseline(null);
    setProblem(null);

    const schedule = (delay) => {
      if (!stopped) timer = setTimeout(tick, delay);
    };

    async function tick() {
      if (document.hidden) return schedule(IDLE_MS);
      let delay = IDLE_MS;
      try {
        const batch = await api.live_events({ since: st.since });
        if (stopped) return;
        setProblem(null);

        if (batch.epoch === 0) {
          // Daemon mati: tidak ada yang bisa dibaca. Tunggu saja.
        } else if (st.epoch !== null && batch.epoch !== st.epoch) {
          // Daemon restart: nomor urut mulai lagi. Buang yang lama dan baca ulang dari awal.
          st.epoch = batch.epoch;
          st.since = 0;
          st.open.clear();
          setEvents([]);
          setBaseline(0);
          return schedule(0);
        } else {
          const firstTime = st.epoch === null;
          st.epoch = batch.epoch;
          st.since = batch.next;
          if (firstTime) setBaseline(batch.next);

          for (const e of batch.events) {
            if (e.kind === "run_started") st.open.add(e.run_id);
            else if (e.kind === "run_finished") st.open.delete(e.run_id);
          }
          if (batch.events.length) st.lastActivity = Date.now();

          const mine = batch.events.filter((e) => e.workflow_id === workflowId);
          if (mine.length) setEvents((prev) => [...prev, ...mine].slice(-KEEP));
          delay = st.open.size || Date.now() - st.lastActivity < RECENT_MS ? FAST_MS : IDLE_MS;
        }
      } catch (e) {
        if (!stopped) {
          if (isOutdatedDaemon(e)) {
            setProblem({ outdated: true });
            delay = OUTDATED_MS;
          } else {
            setProblem({ message: typeof e === "string" ? e : e?.message || String(e) });
          }
        }
      }
      schedule(delay);
    }

    tick();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [workflowId]);

  return { events, baseline, problem, clear: () => setEvents([]) };
}

const STATE_LABEL = { running: "berjalan…", retry: "mengulang…", success: "berhasil", failed: "gagal" };

function firstLine(text, max = 160) {
  const line = (text || "").split("\n")[0];
  return line.length > max ? `${line.slice(0, max)}…` : line;
}

export default function LiveLog({ events, problem, onClear }) {
  const rows = useMemo(() => buildRows(events), [events]);
  const [follow, setFollow] = useState(true);
  // Baris yang dibalik dari kondisi bawaannya (error terbuka, output biasa tertutup).
  const [toggled, setToggled] = useState(() => new Set());
  const listRef = useRef(null);

  // Ikuti baris terbaru, kecuali user sedang membaca ke atas.
  useEffect(() => {
    const el = listRef.current;
    if (follow && el) el.scrollTop = el.scrollHeight;
  }, [rows, follow]);

  const onScroll = (e) => {
    const el = e.currentTarget;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
    setFollow((f) => (f === atBottom ? f : atBottom));
  };

  const toggle = (key) =>
    setToggled((prev) => {
      const next = new Set(prev);
      next.has(key) ? next.delete(key) : next.add(key);
      return next;
    });

  if (!rows.length && problem?.outdated) {
    return (
      <div className="empty-state wide is-warn">
        <Icon name="alertCircle" size={20} />
        <strong>Daemon masih versi lama</strong>
        <span>Daemon yang berjalan belum mendukung log langsung. Matikan lalu nyalakan lagi lewat tombol Daemon di sidebar. Workflow tetap berjalan normal, hanya log langsungnya yang belum tampil.</span>
      </div>
    );
  }

  if (!rows.length && problem) {
    return (
      <div className="empty-state wide is-warn">
        <Icon name="alertCircle" size={20} />
        <strong>Log langsung belum bisa dibaca</strong>
        <span>Daemon menjawab dengan error. Pesannya:</span>
        <code className="live-problem">{problem.message}</code>
      </div>
    );
  }

  if (!rows.length) {
    return (
      <div className="empty-state wide">
        <Icon name="terminalSquare" size={20} />
        <strong>Menunggu eksekusi</strong>
        <span>Langkah muncul di sini saat workflow berjalan, termasuk yang dipicu jadwal atau pantau file.</span>
      </div>
    );
  }

  return (
    <div className="live">
      <div className="live-bar">
        <label className="live-follow">
          <input type="checkbox" checked={follow} onChange={(e) => setFollow(e.target.checked)} />
          Ikuti terbaru
        </label>
        <span className="spacer" />
        <button className="live-clear" onClick={onClear} title="Bersihkan tampilan (riwayat tetap tersimpan)">
          <Icon name="trash" size={14} />
          Bersihkan
        </button>
      </div>
      <ol className="live-list selectable" ref={listRef} onScroll={onScroll}>
        {rows.map((r) => {
          if (r.type === "run-start") {
            return (
              <li key={r.key} className="live-sep">
                <span className="t-time">{JAM_MS.format(r.at)}</span>
                <Icon name="play" size={12} />
                <span>Eksekusi dimulai</span>
              </li>
            );
          }
          if (r.type === "run-end") {
            return (
              <li key={r.key} className={`live-sep live-end st-${r.status}`}>
                <span className="t-time">{JAM_MS.format(r.at)}</span>
                <Icon name={r.status === "success" ? "check" : "x"} size={12} strokeWidth={3} />
                <span>
                  {r.status === "success" ? "Selesai tanpa error" : "Berhenti karena ada node yang gagal"}
                  {r.seconds != null && ` · ${r.seconds.toFixed(2)} dtk`}
                </span>
              </li>
            );
          }
          const secs = stepSeconds(r);
          const shown = r.state === "retry" ? r.error : r.output;
          // Error langsung tampil utuh; output biasa diringkas satu baris dan dibuka lewat klik.
          const isError = r.state === "failed" || r.state === "retry";
          const expandable = shown && (isError || shown.includes("\n") || shown.length > 160);
          const expanded = isError !== toggled.has(r.key);
          return (
            <li key={r.key} className={`live-row row-${r.state}`}>
              <span className="t-time">{JAM_MS.format(r.endedAt ?? r.startedAt ?? 0)}</span>
              <span className={`dot dot-${r.state}`} />
              <strong>{r.label}</strong>
              <em>
                {r.state === "retry" ? `gagal, ulang ke-${r.attempt}…` : STATE_LABEL[r.state]}
                {secs != null && r.state !== "running" && <small> · {secs.toFixed(2)} dtk</small>}
              </em>
              {shown &&
                (expandable ? (
                  <button className="live-out" onClick={() => toggle(r.key)} aria-expanded={expanded} title={expanded ? "Ciutkan" : "Lihat seluruhnya"}>
                    {expanded ? <pre className={isError ? "is-error" : ""}>{shown}</pre> : <span>{firstLine(shown)}</span>}
                  </button>
                ) : (
                  <span className="live-out is-plain">{shown}</span>
                ))}
            </li>
          );
        })}
      </ol>
    </div>
  );
}
