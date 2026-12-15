// Jalankan: node --test src/liveRows.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { DAEMON_LAMA, buildRows, isOutdatedDaemon, latestLiveRun, stepSeconds } from "./liveRows.js";

let seq = 0;
const ev = (kind, extra = {}, run = "r1", at = "2026-01-01T10:00:00.000Z") => ({ seq: ++seq, at, workflow_id: "w", workflow_name: "W", run_id: run, kind, ...extra });
const t = (s) => `2026-01-01T10:00:0${s}.000Z`;

test("langkah diperbarui di tempat: berjalan -> selesai, dengan lama dan penutup", () => {
  const rows = buildRows([
    ev("run_started", {}, "r1", t(0)),
    ev("step_started", { node_id: "a", label: "A" }, "r1", t(0)),
    ev("step_finished", { node_id: "a", label: "A", status: "success", output: "ok" }, "r1", t(2)),
    ev("run_finished", { status: "success" }, "r1", t(3)),
  ]);
  assert.deepEqual(rows.map((r) => r.type), ["run-start", "step", "run-end"]);
  assert.equal(rows[1].state, "success");
  assert.equal(rows[1].output, "ok");
  assert.equal(stepSeconds(rows[1]), 2);
  assert.equal(rows[2].seconds, 3);
});

test("langkah yang belum selesai tetap berjalan", () => {
  const rows = buildRows([ev("run_started"), ev("step_started", { node_id: "a", label: "A" })]);
  assert.equal(rows[1].state, "running");
  assert.equal(stepSeconds(rows[1]), null);
});

test("coba ulang menampilkan error lalu berakhir berhasil", () => {
  const rows = buildRows([
    ev("step_started", { node_id: "a", label: "A" }),
    ev("step_retry", { node_id: "a", label: "A", attempt: 1, error: "timeout" }),
  ]);
  assert.equal(rows[0].state, "retry");
  assert.equal(rows[0].error, "timeout");
  const after = buildRows([
    ev("step_started", { node_id: "a", label: "A" }),
    ev("step_retry", { node_id: "a", label: "A", attempt: 1, error: "timeout" }),
    ev("step_finished", { node_id: "a", label: "A", status: "success", output: "ok" }),
  ]);
  assert.equal(after[0].state, "success");
});

test("step_finished tanpa awal (buffer terpotong) tetap jadi baris", () => {
  const rows = buildRows([ev("step_finished", { node_id: "a", label: "A", status: "failed", output: "rusak" })]);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].state, "failed");
  assert.equal(stepSeconds(rows[0]), null);
});

test("jenis peristiwa asing diabaikan, bukan membuat error", () => {
  assert.deepEqual(buildRows([ev("masa_depan", {})]), []);
});

test("node yang sama di dua eksekusi berbeda tidak tercampur", () => {
  const rows = buildRows([
    ev("step_started", { node_id: "a", label: "A" }, "r1"),
    ev("step_finished", { node_id: "a", label: "A", status: "success", output: "1" }, "r1"),
    ev("step_started", { node_id: "a", label: "A" }, "r2"),
  ]);
  assert.equal(rows.length, 2);
  assert.equal(rows[0].state, "success");
  assert.equal(rows[1].state, "running");
});

test("kanvas hanya diwarnai eksekusi baru setelah baseline", () => {
  seq = 0;
  const events = [
    ev("run_started", {}, "lama"),
    ev("step_finished", { node_id: "a", label: "A", status: "success", output: "" }, "lama"),
    ev("run_finished", { status: "success" }, "lama"),
  ];
  assert.equal(latestLiveRun(events, null), null); // belum tersambung
  assert.equal(latestLiveRun(events, 3), null); // semuanya sudah ada saat tersambung

  const baru = [...events, ev("run_started", {}, "baru"), ev("step_started", { node_id: "a", label: "A" }, "baru")];
  const run = latestLiveRun(baru, 3);
  assert.equal(run.runId, "baru");
  assert.equal(run.running, true);
  assert.deepEqual(run.statuses, { a: "running" }); // warna eksekusi lama tidak ikut

  const selesai = [...baru, ev("step_finished", { node_id: "a", label: "A", status: "failed", output: "x" }, "baru"), ev("run_finished", { status: "failed" }, "baru")];
  const done = latestLiveRun(selesai, 3);
  assert.equal(done.running, false);
  assert.deepEqual(done.statuses, { a: "failed" });
});

test("retry dihitung sebagai berjalan di kanvas", () => {
  seq = 0;
  const run = latestLiveRun([ev("run_started"), ev("step_started", { node_id: "a", label: "A" }), ev("step_retry", { node_id: "a", label: "A", attempt: 1, error: "e" })], 0);
  assert.deepEqual(run.statuses, { a: "running" });
});

test("daemon lama dikenali dari kode error, gangguan lain tidak", () => {
  assert.equal(isOutdatedDaemon(DAEMON_LAMA), true); // Tauri menolak dengan string
  assert.equal(isOutdatedDaemon(new Error(DAEMON_LAMA)), true);
  assert.equal(isOutdatedDaemon("gagal membuka IPC"), false);
  assert.equal(isOutdatedDaemon(undefined), false);
  assert.equal(isOutdatedDaemon(null), false);
});

test("putaran ForEach pada node yang sama menjadi baris terpisah", () => {
  seq = 0;
  const rows = buildRows([
    ev("step_started", { node_id: "b", label: "Kali [1]" }),
    ev("step_started", { node_id: "b", label: "Kali [2]" }),
    ev("step_finished", { node_id: "b", label: "Kali [2]", status: "success", output: "4" }),
    ev("step_finished", { node_id: "b", label: "Kali [1]", status: "success", output: "2" }),
  ]);
  assert.equal(rows.length, 2);
  assert.deepEqual(rows.map((r) => r.output), ["2", "4"]);
});

test("node yang gagal di satu putaran tetap tampil gagal di kanvas", () => {
  seq = 0;
  const events = [
    ev("run_started", {}, "r"),
    ev("step_started", { node_id: "b", label: "Kali [1]" }, "r"),
    ev("step_finished", { node_id: "b", label: "Kali [1]", status: "failed", output: "rusak" }, "r"),
    ev("step_started", { node_id: "b", label: "Kali [2]" }, "r"),
    ev("step_finished", { node_id: "b", label: "Kali [2]", status: "success", output: "ok" }, "r"),
  ];
  assert.equal(latestLiveRun(events, 0).statuses.b, "failed");
});
