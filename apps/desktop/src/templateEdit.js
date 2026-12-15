// Logika murni untuk isian bertemplate: pasangan kurung/kutip dan sisipan
// placeholder. Hasilnya "edit": ganti teks [from, to) lalu atur kursor.

const PAIRS = { "(": ")", "[": "]", "{": "}", '"': '"', "'": "'" };
const CLOSERS = new Set(Object.values(PAIRS));
const WORD = /[\p{L}\p{N}_]/u;

const edit = (from, to, text, caret, caretEnd = caret) => ({ from, to, text, caret, caretEnd });
const move = (caret) => edit(caret, caret, "", caret);

/** Edit untuk satu tombol, atau `null` kalau biarkan perilaku bawaan. */
export function pairEdit(value, start, end, key) {
  const next = value[end] ?? "";
  const prev = value[start - 1] ?? "";
  if (key === "Backspace") {
    const empty = start === end && PAIRS[prev] !== undefined && PAIRS[prev] === next;
    return empty ? edit(start - 1, start + 1, "", start - 1) : null;
  }
  if (key === "Tab") return start === end && CLOSERS.has(next) ? move(start + 1) : null;
  // Mengetik penutup yang sudah ada: cukup lompati.
  if (start === end && key === next && CLOSERS.has(key)) return move(start + 1);

  const close = PAIRS[key];
  if (close === undefined) return null;
  if (start !== end) {
    const inner = value.slice(start, end);
    return edit(start, end, key + inner + close, start + 1, end + 1);
  }
  // Jangan berpasangan di depan teks, dan jangan untuk apostrof (hari Jum'at).
  if (next && !/\s/.test(next) && !CLOSERS.has(next) && next !== "," && next !== ":") return null;
  if (key === close && (WORD.test(prev) || prev === key)) return null;
  return edit(start, start, key + close, start + 1);
}

/** Kurung `{`/`{{` dan sebagian nama tepat sebelum kursor. */
export function placeholderContext(value, caret) {
  const match = /(\{{1,2})([\w.]*)$/.exec(value.slice(0, caret));
  return match ? { openers: match[1].length, partial: match[2], from: match.index } : null;
}

/** Menyisipkan `{{token}}` tanpa menggandakan kurung yang sudah diketik. */
export function insertPlaceholder(value, start, end, token) {
  const text = `{{${token}}}`;
  const context = start === end ? placeholderContext(value, start) : null;
  if (!context) return edit(start, end, text, start + text.length);
  const rest = value.slice(start);
  const tail = /^[\w.]*/.exec(rest)[0];
  const closers = /^\}*/.exec(rest.slice(tail.length))[0].length;
  const to = start + tail.length + Math.min(closers, context.openers);
  return edit(context.from, to, text, context.from + text.length);
}

export const applyEdit = (value, e) => value.slice(0, e.from) + e.text + value.slice(e.to);
