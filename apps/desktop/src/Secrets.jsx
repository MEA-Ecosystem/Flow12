import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import Icon from "./icons";

const NAME_PATTERN = /^[A-Za-z_][A-Za-z0-9_]*$/;

/** Form tambah/edit satu variable. `editing` null berarti membuat baru. */
function VariableForm({ editing, existingNames, onSaved, onCancel, onError }) {
  const [name, setName] = useState(editing?.name ?? "");
  const [isSecret, setIsSecret] = useState(editing?.is_secret ?? true);
  const [value, setValue] = useState(editing?.value ?? "");
  const [showValue, setShowValue] = useState(false);
  const [saving, setSaving] = useState(false);

  // Mengedit secret: isinya tidak pernah dikirim ke UI, jadi field value
  // dikosongkan dan user harus mengetik ulang nilai barunya untuk menimpa.
  const editingSecretValue = editing?.is_secret === true;

  const trimmedName = name.trim();
  const nameTaken = !editing && existingNames.includes(trimmedName);
  const nameValid = NAME_PATTERN.test(trimmedName);
  const canSave = nameValid && !nameTaken && (!editingSecretValue || value !== "") && !saving;

  const submit = async (e) => {
    e.preventDefault();
    if (!canSave) return;
    setSaving(true);
    try {
      await api.set_variable({ name: trimmedName, isSecret, value });
      onSaved();
    } catch (err) {
      onError(err);
      setSaving(false);
    }
  };

  return (
    <form className="secret-form" onSubmit={submit}>
      <div className="field">
        <label className="field-label">Nama variable</label>
        <input
          className="mono"
          placeholder="GITHUB_PAT"
          value={name}
          disabled={!!editing}
          onChange={(e) => setName(e.target.value)}
          autoFocus
        />
        {!nameValid && trimmedName !== "" && (
          <small className="secret-hint secret-hint-error">
            Hanya huruf, angka, dan garis bawah (_), diawali huruf atau garis bawah.
          </small>
        )}
        {nameTaken && <small className="secret-hint secret-hint-error">Nama ini sudah dipakai.</small>}
        <small className="secret-hint">
          Dipanggil di workflow lewat <code>{"{{var." + (trimmedName || "NAMA") + "}}"}</code>
        </small>
      </div>

      <div className="field">
        <label className="field-label">Jenis</label>
        <div className="secret-type-choice">
          <label className={`secret-type-opt ${!isSecret ? "is-selected" : ""}`}>
            <input type="radio" checked={!isSecret} onChange={() => setIsSecret(false)} disabled={!!editing} />
            <div>
              <strong>Plaintext</strong>
              <small>Boleh dilihat & diubah. Untuk yang tidak rahasia, mis. chat ID bot Telegram.</small>
            </div>
          </label>
          <label className={`secret-type-opt ${isSecret ? "is-selected" : ""}`}>
            <input type="radio" checked={isSecret} onChange={() => setIsSecret(true)} disabled={!!editing} />
            <div>
              <strong>Secret</strong>
              <small>Tersimpan di Keychain/Credential Manager OS. Hanya bisa diperbarui & dihapus, tidak bisa dilihat lagi.</small>
            </div>
          </label>
        </div>
        {!!editing && (
          <small className="secret-hint">Jenis tidak bisa diubah lewat form edit ini — hapus lalu buat ulang kalau perlu.</small>
        )}
      </div>

      <div className="field">
        <label className="field-label">
          {editingSecretValue ? "Nilai baru (kosongkan tidak bisa — isi untuk menimpa)" : "Nilai"}
        </label>
        <div className="secret-value-row">
          <input
            className="mono"
            type={showValue ? "text" : "password"}
            placeholder={editingSecretValue ? "ketik nilai baru untuk menimpa" : ""}
            value={value}
            onChange={(e) => setValue(e.target.value)}
          />
          <button type="button" className="btn btn-small secret-eye" onClick={() => setShowValue((v) => !v)} title={showValue ? "Sembunyikan" : "Tampilkan"}>
            <Icon name={showValue ? "eyeOff" : "eye"} size={16} />
          </button>
        </div>
      </div>

      <div className="secret-form-actions">
        <button type="button" className="btn btn-small" onClick={onCancel}>
          Batal
        </button>
        <button type="submit" className="btn btn-small btn-primary" disabled={!canSave}>
          {saving ? "Menyimpan…" : "Simpan"}
        </button>
      </div>
    </form>
  );
}

export default function Secrets({ onClose, onError }) {
  const [list, setList] = useState(null); // null = belum dimuat
  const [editing, setEditing] = useState(undefined); // undefined = form tertutup, null = buat baru, object = edit
  const [confirmDelete, setConfirmDelete] = useState(null);

  const [copied, setCopied] = useState(null); // nama variable yang baru disalin
  const copyTimer = useRef(null);
  useEffect(() => () => clearTimeout(copyTimer.current), []);

  // Yang disalin selalu rujukannya, bukan nilainya: itu yang ditempel di node.
  const copy = async (name) => {
    try {
      await navigator.clipboard.writeText(`{{var.${name}}}`);
      setCopied(name);
      clearTimeout(copyTimer.current);
      copyTimer.current = setTimeout(() => setCopied(null), 1500);
    } catch (err) {
      onError(err);
    }
  };

  const refresh = () => api.list_variables().then(setList).catch(onError);
  useEffect(() => {
    refresh();
    const onKey = (e) => e.key === "Escape" && !document.querySelector(".drawer, .daemon-pop") && editing === undefined && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [editing]);

  const remove = async (name) => {
    try {
      await api.delete_variable({ name });
      setConfirmDelete(null);
      refresh();
    } catch (err) {
      onError(err);
    }
  };

  return (
    <div className="settings-page" aria-label="Secret">
      <div className="settings-wrap">
        <h1>Secret</h1>
        <section>
          <h2>{list?.length ? `${list.length} variable global` : "Variable global"}</h2>
          <details className="secret-intro">
            <summary>
              Cara pakai: <code className="mono">{"{{var.NAMA}}"}</code>
            </summary>
            <p>
              Dipasang sekali di sini, lalu dipanggil dari workflow mana pun. Klik variable untuk menyalin rujukannya.{" "}
              <b>Secret</b> (mis. password, API key) tersimpan di Keychain/Credential Manager bawaan OS dan tidak pernah
              bisa dibaca kembali lewat Flow12, hanya diperbarui atau dihapus. <b>Plaintext</b> (mis. chat ID, nama
              folder) boleh dilihat kembali. Ekspor workflow hanya membawa teks <code className="mono">{"{{var.NAMA}}"}</code>,
              bukan nilainya.
            </p>
          </details>

          {editing !== undefined ? (
            <VariableForm
              editing={editing}
              existingNames={(list ?? []).map((v) => v.name)}
              onSaved={() => {
                setEditing(undefined);
                refresh();
              }}
              onCancel={() => setEditing(undefined)}
              onError={onError}
            />
          ) : (
            <button className="btn btn-small btn-primary" onClick={() => setEditing(null)}>
              + Tambah variable
            </button>
          )}
        </section>

        {list && list.length > 0 && (
          <section>
            <ul className="secret-list">
              {list.map((v) => (
                <li key={v.name} className="secret-row">
                  <button
                    type="button"
                    className="secret-row-copy"
                    onClick={() => copy(v.name)}
                    title={`${v.name}\nKlik untuk menyalin {{var.${v.name}}}`}
                  >
                    <Icon name={v.is_secret ? "key" : "file"} size={16} />
                    <span className="secret-row-text">
                      <span className="secret-row-name mono">{v.name}</span>
                      <span className={`secret-row-meta ${copied === v.name ? "is-copied" : ""}`} aria-live="polite">
                        {copied === v.name ? `Tersalin: {{var.${v.name}}}` : v.is_secret ? "Secret, tersembunyi" : `Plaintext, ${v.value}`}
                      </span>
                    </span>
                  </button>
                  <span className="secret-row-actions">
                    {confirmDelete === v.name ? (
                      <>
                        <button className="btn btn-small" onClick={() => setConfirmDelete(null)}>
                          Batal
                        </button>
                        <button className="btn btn-small btn-danger" onClick={() => remove(v.name)}>
                          Yakin, hapus
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          className="btn btn-small"
                          onClick={() => setEditing({ name: v.name, is_secret: v.is_secret, value: v.value ?? "" })}
                          title="Perbarui nilai"
                        >
                          <Icon name="pencil" size={14} />
                        </button>
                        <button className="btn btn-small btn-danger" onClick={() => setConfirmDelete(v.name)} title="Hapus">
                          <Icon name="trash" size={14} />
                        </button>
                      </>
                    )}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        )}

        {list && list.length === 0 && (
          <section>
            <p className="secret-empty">Belum ada variable. Tambahkan satu di atas.</p>
          </section>
        )}
      </div>
    </div>
  );
}
