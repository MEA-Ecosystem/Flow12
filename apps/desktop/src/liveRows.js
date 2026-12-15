// Logika murni untuk log real-time: mengubah daftar peristiwa dari daemon
// (lihat core/daemon/src/live_log.rs) menjadi baris tampilan dan status node.
// Dipisah dari React supaya mudah dites.

const ms = (iso) => new Date(iso).getTime();

/**
 * Satu baris per langkah (diperbarui di tempat: berjalan → berhasil/gagal),
 * ditambah penanda awal dan akhir tiap eksekusi.
 *
 * Baris langkah: { type: "step", key, runId, nodeId, label, state, attempt,
 *   error, output, startedAt, endedAt }, state: running | retry | success | failed
 * Penanda: { type: "run-start" | "run-end", key, runId, at, status?, seconds? }
 */
export function buildRows(events) {
  const rows = [];
  const steps = new Map();
  const runStart = new Map();

  for (const e of events) {
    const at = ms(e.at);
    // Label ikut jadi kunci: putaran ForEach memakai node yang sama berkali-kali,
    // dan daemon menandai tiap putaran lewat label ("Nama [2]").
    const key = `${e.run_id}:${e.node_id}:${e.label}`;
    switch (e.kind) {
      case "run_started":
        runStart.set(e.run_id, at);
        rows.push({ type: "run-start", key: `s${e.seq}`, runId: e.run_id, at });
        break;
      case "step_started": {
        const row = { type: "step", key, runId: e.run_id, nodeId: e.node_id, label: e.label, state: "running", attempt: 0, error: "", output: "", startedAt: at, endedAt: null };
        steps.set(key, row);
        rows.push(row);
        break;
      }
      case "step_retry": {
        const row = steps.get(key);
        if (row) Object.assign(row, { state: "retry", attempt: e.attempt, error: e.error, label: e.label });
        break;
      }
      case "step_finished": {
        let row = steps.get(key);
        if (!row) {
          // Awal langkah sudah terbuang dari buffer atau tampilan dibersihkan.
          row = { type: "step", key, runId: e.run_id, nodeId: e.node_id, label: e.label, state: "running", attempt: 0, error: "", output: "", startedAt: null, endedAt: null };
          steps.set(key, row);
          rows.push(row);
        }
        Object.assign(row, { state: e.status, output: e.output, label: e.label, endedAt: at });
        break;
      }
      case "run_finished": {
        const start = runStart.get(e.run_id);
        rows.push({ type: "run-end", key: `e${e.seq}`, runId: e.run_id, at, status: e.status, seconds: start == null ? null : Math.max(0, (at - start) / 1000) });
        break;
      }
      default:
        break; // jenis peristiwa baru dari daemon yang lebih baru: abaikan
    }
  }
  return rows;
}

/** Eksekusi terbaru yang dimulai setelah `baseline`, atau null. */
export function latestLiveRun(events, baseline) {
  if (baseline == null) return null;
  let runId = null;
  for (const e of events) if (e.kind === "run_started" && e.seq > baseline) runId = e.run_id;
  if (!runId) return null;

  const statuses = {};
  let running = true;
  for (const e of events) {
    if (e.run_id !== runId) continue;
    // Node yang pernah gagal (di salah satu putaran) tetap tampil gagal.
    if (e.kind === "step_started" || e.kind === "step_retry") {
      if (statuses[e.node_id] !== "failed") statuses[e.node_id] = "running";
    } else if (e.kind === "step_finished") {
      if (e.status === "failed" || statuses[e.node_id] !== "failed") statuses[e.node_id] = e.status;
    } else if (e.kind === "run_finished") running = false;
  }
  return { runId, running, statuses };
}

/** Kode error dari perintah Tauri `live_events` untuk daemon yang lebih lama dari aplikasi. */
export const DAEMON_LAMA = "daemon_lama";

/** Apakah error polling berarti daemon perlu dimulai ulang (bukan gangguan sesaat). */
export function isOutdatedDaemon(error) {
  return String(error?.message ?? error) === DAEMON_LAMA;
}

/** Lama langkah dalam detik, atau null kalau awal/akhirnya tidak diketahui. */
export function stepSeconds(row) {
  if (row.startedAt == null || row.endedAt == null) return null;
  return Math.max(0, (row.endedAt - row.startedAt) / 1000);
}
