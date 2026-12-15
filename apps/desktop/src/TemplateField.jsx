// Isian node dengan pasangan kurung/kutip otomatis dan sisipan variable.
import { useRef, useState } from "react";
import { api } from "./api";
import { insertPlaceholder, pairEdit, placeholderContext } from "./templateEdit";

const NAME_PATTERN = /^[A-Za-z_][A-Za-z0-9_]*$/;

/**
 * `vars`: isian ini mengenal `{{var.NAMA}}` (tombol `{ }` dan saran saat
 * mengetik `{{`). `prev`: tawarkan juga `{{prev.output}}`.
 */
export default function TemplateField({ value, onChange, multiline, vars = true, prev = true, label, ...props }) {
  const input = useRef(null);
  const [menu, setMenu] = useState(null); // null | { mode: "auto" | "button", partial }
  const [variables, setVariables] = useState([]);
  const [active, setActive] = useState(0);
  const [draft, setDraft] = useState(null); // form "buat variable baru"
  const [error, setError] = useState("");

  const close = () => {
    setMenu(null);
    setDraft(null);
    setError("");
  };

  const open = (mode, partial = "") => {
    setMenu({ mode, partial });
    setActive(0);
    api.list_variables().then(setVariables).catch((e) => setError(String(e)));
  };

  // Lewat execCommand supaya Ctrl+Z bawaan tetap jalan.
  const run = (e) => {
    const el = input.current;
    el.focus();
    el.setSelectionRange(e.from, e.to);
    if (e.from !== e.to || e.text) {
      const ok = e.text ? document.execCommand("insertText", false, e.text) : document.execCommand("delete");
      if (!ok) {
        el.setRangeText(e.text, e.from, e.to);
        onChange(el.value);
      }
    }
    el.setSelectionRange(e.caret, e.caretEnd);
    // Saat input terpicu di atas, kursor belum di posisi akhirnya.
    suggest(el);
  };

  const needle = (menu?.partial ?? "").toLowerCase();
  const options = [
    ...variables.map((v) => ({ token: `var.${v.name}`, title: v.name, note: v.is_secret ? "Secret" : "Plaintext" })),
    ...(prev ? [{ token: "prev.output", title: "prev.output", note: "Output node sebelumnya" }] : []),
  ].filter((o) => o.token.toLowerCase().includes(needle));

  const pick = (token) => {
    const el = input.current;
    run(insertPlaceholder(el.value, el.selectionStart, el.selectionEnd, token));
    close();
  };

  const onKeyDown = (event) => {
    if (event.nativeEvent.isComposing) return;
    const { key } = event;
    const handled = () => {
      event.preventDefault();
      event.stopPropagation();
    };
    if (menu) {
      if (key === "Escape") return handled(), close();
      if (options.length && (key === "ArrowDown" || key === "ArrowUp")) {
        handled();
        const step = key === "ArrowDown" ? 1 : -1;
        return setActive((i) => (i + step + options.length) % options.length);
      }
      if (options[active] && (key === "Enter" || (key === "Tab" && !event.shiftKey))) {
        return handled(), pick(options[active].token);
      }
    }
    // AltGr (Ctrl+Alt) dipakai sebagian keyboard untuk mengetik kurung.
    const shortcut = event.metaKey || (event.ctrlKey && !event.altKey);
    if (shortcut || (key === "Tab" && event.shiftKey)) return;
    const el = event.currentTarget;
    const e = pairEdit(el.value, el.selectionStart, el.selectionEnd, key);
    if (e) {
      handled();
      run(e);
    }
  };

  /** Membuka atau menutup saran sesuai teks di depan kursor. */
  const suggest = (el) => {
    if (!vars) return;
    const context = placeholderContext(el.value, el.selectionStart);
    if (context?.openers === 2) open("auto", context.partial);
    else setMenu((m) => (m?.mode === "auto" ? null : m));
  };

  const onInput = (event) => {
    onChange(event.target.value);
    suggest(event.target);
  };

  const save = async () => {
    const name = draft.name.trim();
    if (!NAME_PATTERN.test(name)) return setError("Nama hanya huruf, angka, dan _, tidak diawali angka.");
    if (variables.some((v) => v.name === name)) return setError("Nama ini sudah dipakai.");
    if (!draft.value) return setError("Nilai belum diisi.");
    try {
      await api.set_variable({ name, isSecret: draft.secret, value: draft.value });
      pick(`var.${name}`);
    } catch (e) {
      setError(String(e));
    }
  };

  const Tag = multiline ? "textarea" : "input";
  return (
    <div className="tfield" onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && close()}>
      <div className="tfield-row">
        <Tag ref={input} aria-label={label} value={value} onChange={onInput} onKeyDown={onKeyDown}
          onClick={() => menu?.mode === "auto" && close()} spellCheck={false} {...props} />
        {vars && (
          <button type="button" className="btn btn-small tfield-btn" title="Sisipkan variable" aria-label="Sisipkan variable"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              if (menu) return close();
              input.current.focus();
              open("button");
            }}>
            {"{ }"}
          </button>
        )}
      </div>

      {menu && (
        <div className="tfield-menu" ref={(el) => el?.scrollIntoView({ block: "nearest" })}>
          {draft ? (
            <div className="tfield-new" onKeyDown={(e) => {
              if (e.key === "Enter") e.preventDefault(), save();
              if (e.key === "Escape") e.stopPropagation(), close(), input.current.focus();
            }}>
              <input className="mono" autoFocus placeholder="NAMA_VARIABLE" aria-label="Nama variable" value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
              <input type={draft.secret ? "password" : "text"} placeholder="Nilai" aria-label="Nilai variable" value={draft.value}
                onChange={(e) => setDraft({ ...draft, value: e.target.value })} />
              <label className="tfield-check">
                <input type="checkbox" checked={draft.secret} onChange={(e) => setDraft({ ...draft, secret: e.target.checked })} />
                Secret (disembunyikan)
              </label>
              <button type="button" className="btn btn-small btn-primary" onClick={save}>Simpan dan sisipkan</button>
            </div>
          ) : (
            <>
              <ul role="listbox">
                {options.map((o, i) => (
                  <li key={o.token} role="option" aria-selected={i === active}>
                    <button type="button" tabIndex={-1} onMouseDown={(e) => e.preventDefault()} onClick={() => pick(o.token)}>
                      <span className="mono">{o.title}</span>
                      <small>{o.note}</small>
                    </button>
                  </li>
                ))}
              </ul>
              {options.length === 0 && <p className="tfield-empty">Tidak ada yang cocok.</p>}
              <button type="button" className="tfield-add" onMouseDown={(e) => e.preventDefault()}
                onClick={() => setDraft({ name: "", value: "", secret: true })}>
                + Buat variable baru
              </button>
            </>
          )}
          {error && <p className="tfield-error">{error}</p>}
        </div>
      )}
    </div>
  );
}
