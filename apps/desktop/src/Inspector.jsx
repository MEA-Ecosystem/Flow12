import { useEffect, useState } from "react";
import { api } from "./api";
import { KINDS, TRIGGERS } from "./kinds";
import Icon from "./icons";

const PRESETS = [
  ["Tiap hari jam 9", "0 9 * * *"],
  ["Hari kerja jam 9", "0 9 * * 1-5"],
  ["Tiap jam", "0 * * * *"],
  ["Tiap 15 menit", "*/15 * * * *"],
  ["Tiap Senin jam 8", "0 8 * * 1"],
];
const WAKTU = new Intl.DateTimeFormat("id-ID", { dateStyle: "full", timeStyle: "short" });

/** Isian jadwal cron dengan contoh siap pilih dan pratinjau waktu jalan berikutnya. */
function CronField({ value, onChange }) {
  const [preview, setPreview] = useState({ runs: [] });
  useEffect(() => {
    const timer = setTimeout(() => {
      api
        .check_cron({ expr: value })
        .then((runs) => setPreview({ runs }))
        .catch((e) => setPreview({ error: typeof e === "string" ? e : e.message }));
    }, 300);
    return () => clearTimeout(timer);
  }, [value]);

  const preset = PRESETS.find(([, expr]) => expr === value)?.[1] ?? "";
  return (
    <>
      <Field label="Contoh jadwal">
        <select value={preset} onChange={(e) => e.target.value && onChange(e.target.value)}>
          <option value="">Atur sendiri…</option>
          {PRESETS.map(([label, expr]) => (
            <option key={expr} value={expr}>
              {label}
            </option>
          ))}
        </select>
      </Field>
      <Field label="Jadwal cron" hint="Lima kolom: menit jam tanggal bulan hari. Waktu lokal.">
        <input className="mono" value={value} onChange={(e) => onChange(e.target.value)} />
      </Field>
      {preview.error ? (
        <p className="cron-result cron-bad">Jadwal tidak valid: {preview.error}</p>
      ) : (
        <div className="cron-result">
          <span>Berikutnya berjalan:</span>
          <ul>
            {preview.runs.map((t) => (
              <li key={t}>{WAKTU.format(new Date(t))}</li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

function Field({ label, hint, children }) {
  return (
    <label className="field">
      <span className="field-label">{label}</span>
      {children}
      {hint && <span className="field-hint">{hint}</span>}
    </label>
  );
}

const PREV = "Bisa memakai {{prev.output}} untuk output node sebelumnya.";
const JS = "Variabel: prev (teks) dan json (hasil parse, atau null).";

export default function Inspector({ node, onChange, onRetype, step }) {
  const [tab, setTab] = useState("settings");
  const { form } = node.data;
  const set = (patch) => onChange({ form: { ...form, ...patch } });
  const text = (key, props = {}) => (
    <input value={form[key] ?? ""} onChange={(e) => set({ [key]: e.target.value })} {...props} />
  );
  const area = (key, rows = 3, props = {}) => (
    <textarea rows={rows} value={form[key] ?? ""} onChange={(e) => set({ [key]: e.target.value })} {...props} />
  );

  return (
    <div className="inspector">
      <div className="tabs" role="tablist">
        {[
          ["settings", "Pengaturan"],
          ["output", "Hasil"],
        ].map(([id, label]) => (
          <button key={id} role="tab" aria-selected={tab === id} onClick={() => setTab(id)}>
            {label}
            {id === "output" && step && <span className={`tab-dot dot-${step.status}`} />}
          </button>
        ))}
      </div>

      {tab === "output" ? (
        <div className="inspector-body">
          {step ? (
            <>
              <div className={`result-chip chip-${step.status}`}>
                <Icon name={step.status === "success" ? "checkCircle" : "alertCircle"} size={16} />
                {step.status === "success" ? "Berhasil dijalankan" : "Gagal dijalankan"}
              </div>
              <pre className="output-box">{step.output ? step.output : "(kosong)"}</pre>
            </>
          ) : (
            <div className="empty-state">
              <Icon name="terminalSquare" size={22} />
              <strong>Belum ada hasil</strong>
              <span>Jalankan workflow untuk melihat output node ini.</span>
            </div>
          )}
        </div>
      ) : (
        <div className="inspector-body">
          <Field label="Nama node">
            <input value={node.data.label} onChange={(e) => onChange({ label: e.target.value })} />
          </Field>
          {!node.data.isEntry && (
            <Field label="Coba ulang kalau gagal" hint="0 sampai 10 kali, jedanya makin lama.">
              <input type="number" min="0" max="10" value={node.data.run?.retries ?? 0}
                onChange={(e) => onChange({ run: { ...node.data.run, retries: Math.min(10, Math.max(0, Number(e.target.value) || 0)) } })} />
            </Field>
          )}
          {form.type === "RunShellCommand" && (
            <Field label="Batas waktu (detik)" hint="Kosong berarti tanpa batas.">
              <input type="number" min="1" value={node.data.run?.timeout_secs ?? ""}
                onChange={(e) => onChange({ run: { ...node.data.run, timeout_secs: Number(e.target.value) > 0 ? Math.floor(Number(e.target.value)) : undefined } })} />
            </Field>
          )}

          {node.data.isEntry && (
            <Field label="Pemicu">
              <select value={form.type} onChange={(e) => onRetype(e.target.value)}>
                {TRIGGERS.map((t) => (
                  <option key={t} value={t}>
                    {KINDS[t].title}
                  </option>
                ))}
              </select>
            </Field>
          )}

          {form.type === "TriggerSchedule" && (
            <CronField value={form.cron_expr} onChange={(cron_expr) => set({ cron_expr })} />
          )}
          {form.type === "TriggerFileWatch" && (
            <>
              <Field label="Folder" hint="Output node ini: path file yang baru, berubah, atau terhapus.">
                {text("path", { placeholder: "~/Downloads" })}
              </Field>
              <Field label="Pola nama file" hint="Opsional, contoh: *.jpg">
                {text("pattern")}
              </Field>
            </>
          )}
          {form.type === "TriggerManual" && (
            <p className="note">Workflow berjalan saat kamu menekan tombol Jalankan.</p>
          )}

          {form.type === "RunShellCommand" && (
            <>
              <Field label="Program" hint="Dijalankan langsung, bukan lewat shell. Untuk pipe pakai sh -c (Linux/macOS) atau cmd /C (Windows).">
                {text("command", { className: "mono", placeholder: "git" })}
              </Field>
              <Field label="Argumen (satu per baris)" hint={PREV}>
                {area("argsText", 4)}
              </Field>
              <Field label="Folder kerja" hint="Opsional.">
                {text("working_dir")}
              </Field>
            </>
          )}
          {form.type === "ReadFile" && (
            <Field label="Path file" hint={PREV}>
              {text("path")}
            </Field>
          )}
          {form.type === "WriteFile" && (
            <>
              <Field label="Path file" hint="Menimpa file lama; folder dibuat otomatis.">
                {text("path")}
              </Field>
              <Field label="Isi" hint={PREV}>
                {area("content", 5)}
              </Field>
            </>
          )}
          {form.type === "ListFiles" && (
            <>
              <Field label="Folder" hint={PREV}>
                {text("path")}
              </Field>
              <Field label="Pola nama file" hint="Opsional, contoh: *.pdf. Output: satu path per baris.">
                {text("pattern")}
              </Field>
            </>
          )}
          {form.type === "AppendFile" && (
            <>
              <Field label="Path file" hint="Dibuat kalau belum ada; folder dibuat otomatis.">
                {text("path")}
              </Field>
              <Field label="Isi yang ditambahkan" hint={PREV}>
                {area("content", 5)}
              </Field>
            </>
          )}
          {(form.type === "MoveFile" || form.type === "CopyFile") && (
            <>
              <Field label="Dari" hint={PREV}>
                {text("from")}
              </Field>
              <Field label="Ke" hint="Folder tujuan dibuat otomatis kalau belum ada.">
                {text("to")}
              </Field>
            </>
          )}
          {form.type === "DeleteFile" && (
            <>
              <Field label="Path file/folder" hint={PREV}>
                {text("path")}
              </Field>
              <label className="field field-checkbox">
                <input
                  type="checkbox"
                  checked={form.recursive ?? false}
                  onChange={(e) => set({ recursive: e.target.checked })}
                />
                <span className="field-label">Hapus isi folder juga (rekursif)</span>
              </label>
            </>
          )}
          {form.type === "Query" && (
            <>
              <Field label="Format">
                <select value={form.format ?? "json"} onChange={(e) => set({ format: e.target.value })}>
                  <option value="json">JSON</option>
                  <option value="csv">CSV</option>
                </select>
              </Field>
              <Field
                label="Jalur nilai"
                hint={
                  form.format === "csv"
                    ? "Format baris.kolom, dimulai dari 0 (tidak termasuk header). Contoh: 0.nama atau 0.2"
                    : "Dipisah titik, angka berarti index array. Contoh: items.0.name. Kosongkan untuk ambil semua."
                }
              >
                {text("path", { className: "mono", placeholder: form.format === "csv" ? "0.nama" : "items.0.name" })}
              </Field>
            </>
          )}
          {form.type === "HttpRequest" && (
            <>
              <div className="field-row">
                <Field label="Metode">
                  <select value={form.method} onChange={(e) => set({ method: e.target.value })}>
                    {["GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => (
                      <option key={m}>{m}</option>
                    ))}
                  </select>
                </Field>
              </div>
              <Field label="URL" hint={PREV}>
                {text("url")}
              </Field>
              <Field label="Header (Nama: nilai, satu per baris)">{area("headersText", 3)}</Field>
              <Field label="Body" hint="Opsional. Output node: isi respons. Status bukan 2xx dianggap gagal.">
                {area("body", 4)}
              </Field>
            </>
          )}
          {form.type === "Condition" && (
            <Field label="Ekspresi JavaScript (true/false)" hint={`${JS} Data diteruskan apa adanya ke cabang.`}>
              {area("expression", 4, { spellCheck: false })}
            </Field>
          )}
          {form.type === "Transform" && (
            <>
              <Field label="Bahasa">
                <select value={form.language ?? "javascript"} onChange={(e) => set({ language: e.target.value })}>
                  <option value="javascript">JavaScript</option>
                  <option value="python">Python 3</option>
                </select>
              </Field>
              <Field
                label={form.language === "python" ? "Skrip Python" : "Ekspresi JavaScript"}
                hint={
                  form.language === "python"
                    ? "Tersedia prev (teks) dan json (hasil parse, atau None). Baris terakhir jadi hasil. Butuh Python 3 terpasang; batas waktu 60 detik."
                    : `${JS} Hasil non-teks diubah jadi JSON.`
                }
              >
                {area("expression", 4, { spellCheck: false })}
              </Field>
            </>
          )}
        </div>
      )}
    </div>
  );
}
