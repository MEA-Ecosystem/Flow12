import assert from "node:assert/strict";
import { test } from "node:test";
import { applyEdit, insertPlaceholder, pairEdit } from "./templateEdit.js";

// "|" menandai posisi kursor.
const at = (s) => [s.replace("|", ""), s.indexOf("|")];
const show = (value, e) => {
  const out = applyEdit(value, e);
  return out.slice(0, e.caret) + "|" + out.slice(e.caret);
};
const press = (s, key) => {
  const [value, i] = at(s);
  const e = pairEdit(value, i, i, key);
  return e && show(value, e);
};
const insert = (s) => {
  const [value, i] = at(s);
  return show(value, insertPlaceholder(value, i, i, "var.A"));
};

test("pasangan kurung dan kutip", () => {
  assert.equal(press("|", "{"), "{|}");
  assert.equal(press("{|}", "{"), "{{|}}");
  assert.equal(press("a: |", '"'), 'a: "|"');
  assert.equal(press('"x|"', '"'), '"x"|');
  assert.equal(press("(|)", "Backspace"), "|");
  assert.equal(press("(a|)", "Tab"), "(a)|");
  assert.equal(press("Jum|", "'"), null);
  assert.equal(press("|teks", "("), null);
  assert.equal(press("abc|", "Tab"), null);
});

test("teks terpilih dibungkus", () => {
  const e = pairEdit("halo", 0, 4, '"');
  assert.equal(applyEdit("halo", e), '"halo"');
  assert.deepEqual([e.caret, e.caretEnd], [1, 5]);
});

test("placeholder tidak menggandakan kurung", () => {
  assert.equal(insert("x/|"), "x/{{var.A}}|");
  assert.equal(insert("{|}"), "{{var.A}}|");
  assert.equal(insert("{{|}}"), "{{var.A}}|");
  assert.equal(insert("{{va|}}/y"), "{{var.A}}|/y");
  assert.equal(insert("{{var.LAMA|}}"), "{{var.A}}|");
  // Kurung JSON di luar placeholder tidak ikut dimakan.
  assert.equal(insert('{"id": {{|}}}'), '{"id": {{var.A}}|}');
});
