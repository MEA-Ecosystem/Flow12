// Jalankan: node --test src/workflowTree.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { ancestorsOf, buildTree, candidateChildren, childIds, flattenTree, parentsMap } from "./workflowTree.js";

const sub = (id) => ({ kind: { type: "SubWorkflow", workflow_id: id } });
const wf = (id, name, ...anak) => ({
  id,
  name,
  nodes: { t: { kind: { type: "TriggerManual" } }, ...Object.fromEntries(anak.map((a, i) => [`s${i}`, sub(a)])) },
});

// Induk -> [Bersihkan, Lapor]; Bersihkan -> [Hapus]; Lapor -> [Hapus]; Mandiri berdiri sendiri.
const list = [
  wf("hapus", "Hapus"),
  wf("lapor", "Lapor", "hapus"),
  wf("bersih", "Bersihkan", "hapus"),
  wf("induk", "Induk", "bersih", "lapor", "bersih"),
  wf("mandiri", "Mandiri"),
];

test("childIds membuang duplikat dan node yang belum memilih workflow", () => {
  assert.deepEqual(childIds(list[3]).sort(), ["bersih", "lapor"]);
  const kosong = { id: "x", name: "x", nodes: { s: sub("") } };
  assert.deepEqual(childIds(kosong), []);
});

test("parentsMap mencatat semua induk sebuah anak", () => {
  assert.deepEqual(parentsMap(list).get("hapus").map((w) => w.id).sort(), ["bersih", "lapor"]);
});

test("akar pohon hanya workflow yang tidak dipakai workflow lain", () => {
  const tree = buildTree(list);
  assert.deepEqual(tree.map((n) => n.wf.id).sort(), ["induk", "mandiri"]);
});

test("anak dipakai banyak induk muncul di tiap induk, dengan key berbeda", () => {
  const rows = flattenTree(buildTree(list));
  const hapus = rows.filter((r) => r.wf.id === "hapus");
  assert.equal(hapus.length, 2);
  assert.notEqual(hapus[0].key, hapus[1].key);
  assert.ok(hapus.every((r) => r.depth === 2 && !r.hasChildren));
});

test("cabang yang ditutup menyembunyikan anak-anaknya", () => {
  const tree = buildTree(list);
  const induk = tree.find((n) => n.wf.id === "induk");
  const rows = flattenTree(tree, new Set([induk.key]));
  assert.deepEqual(rows.map((r) => r.wf.id).sort(), ["induk", "mandiri"]);
  assert.equal(rows.find((r) => r.wf.id === "induk").open, false);
});

test("anak yang sudah dihapus dilewati, bukan membuat pohon rusak", () => {
  const rows = flattenTree(buildTree([wf("a", "A", "hilang")]));
  assert.deepEqual(rows.map((r) => r.wf.id), ["a"]);
  assert.equal(rows[0].hasChildren, false);
});

test("putaran hasil edit manual tidak membuat daftar kosong atau berulang tanpa henti", () => {
  const rows = flattenTree(buildTree([wf("a", "A", "b"), wf("b", "B", "a")]));
  assert.ok(rows.length >= 2 && rows.length <= 4);
});

test("leluhur dihitung bertingkat", () => {
  assert.deepEqual([...ancestorsOf(list, "hapus")].sort(), ["bersih", "induk", "lapor"]);
});

test("pilihan anak tidak memuat dirinya sendiri maupun leluhurnya", () => {
  const ids = candidateChildren(list, "bersih").map((w) => w.id);
  assert.ok(!ids.includes("bersih") && !ids.includes("induk"));
  assert.ok(ids.includes("hapus") && ids.includes("lapor") && ids.includes("mandiri"));
});
