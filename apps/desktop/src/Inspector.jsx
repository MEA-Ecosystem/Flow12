import { useContext, useEffect, useState } from "react";
import { api } from "./api";
import { KINDS, TRIGGERS, clampConcurrency, parallelCount } from "./kinds";
import Icon from "./icons";
import TemplateField from "./TemplateField";
import { WorkflowsContext } from "./WorkflowsContext";
import { candidateChildren, parentsMap } from "./workflowTree";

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

function Field({ label, hint, children, as: Tag = "label" }) {
  return (
    <Tag className="field">
      <span className="field-label">{label}</span>
      {children}
      {hint && <span className="field-hint">{hint}</span>}
    </Tag>
  );
}

/** Pilihan variable global. Hanya nama yang dimuat; nilainya tidak pernah
 *  disimpan di node (daemon yang membacanya saat berjalan). */
function VarSelect({ value, onChange, secretOnly = true }) {
  const [vars, setVars] = useState(null);
  const load = () => api.list_variables().then(setVars).catch(() => setVars([]));
  useEffect(() => {
    load();
  }, []);
  const options = (vars ?? []).filter((v) => !secretOnly || v.is_secret);
  const missing = value && vars !== null && !options.some((v) => v.name === value);
  return (
    <select className="mono" value={value ?? ""} onChange={(e) => onChange(e.target.value)} onFocus={load}>
      <option value="">{vars === null ? "Memuat…" : options.length ? "— pilih variable —" : "Belum ada variable rahasia"}</option>
      {missing && <option value={value}>{value} (tidak ditemukan)</option>}
      {options.map((v) => (
        <option key={v.name} value={v.name}>
          {v.name}
        </option>
      ))}
    </select>
  );
}

const VAR_HINT = 'Belum ada? Buka kolom bertemplate mana pun, pilih "+ Buat variable baru" (centang rahasia), lalu pilih di sini. Nilainya tidak pernah ditampilkan atau dikirim ke AI.';

/** Pilihan workflow yang dijalankan node SubWorkflow. Hanya menyimpan ID-nya; isi dibaca dari workflow aslinya. */
function SubWorkflowFields({ node, onChange }) {
  const { list, currentId, open } = useContext(WorkflowsContext);
  const { form } = node.data;
  const child = list.find((w) => w.id === form.workflow_id);
  const options = candidateChildren(list, currentId);
  const alsoUsedBy = (child ? (parentsMap(list).get(child.id) || []) : []).filter((w) => w.id !== currentId);

  const pick = (id) => {
    const picked = list.find((w) => w.id === id);
    // Nama node ikut nama workflow yang dipilih, selama belum diganti manual.
    const auto = node.data.label === KINDS.SubWorkflow.title || node.data.label === child?.name;
    onChange({ form: { ...form, workflow_id: id }, ...(picked && auto ? { label: picked.name } : {}) });
  };

  return (
    <>
      <Field label="Workflow yang dijalankan" hint="Data masuk node ini menjadi input workflow itu, dan hasil akhirnya menjadi output node ini.">
        <select value={form.workflow_id} onChange={(e) => pick(e.target.value)}>
          <option value="">Pilih workflow…</option>
          {form.workflow_id && !child && <option value={form.workflow_id}>(tidak ditemukan)</option>}
          {options.map((w) => (
            <option key={w.id} value={w.id}>
              {w.name}
            </option>
          ))}
        </select>
      </Field>
      {child ? (
        <>
          <button type="button" className="btn btn-small" onClick={() => open(child.id)} title="Buka workflow asli untuk mengeditnya">
            <Icon name="folder" size={15} />
            Buka workflow asli
          </button>
          <p className="note">
            Isinya tidak disalin ke sini, jadi hanya bisa diedit di workflow aslinya. Perubahan di sana langsung berlaku di semua workflow yang memakainya.
          </p>
          {alsoUsedBy.length > 0 && <p className="note">Dipakai juga oleh: {alsoUsedBy.map((w) => w.name).join(", ")}.</p>}
          {child.pending_review && (
            <p className="note is-warn">Workflow ini belum kamu periksa (dibuat AI atau diimpor), jadi belum akan dijalankan. Buka dan aktifkan dulu.</p>
          )}
        </>
      ) : form.workflow_id ? (
        <p className="note is-warn">Workflow ini sudah tidak ada (mungkin dihapus). Pilih workflow lain supaya node ini bisa jalan.</p>
      ) : null}
    </>
  );
}

const PREV = "Bisa memakai {{prev.output}} untuk output node sebelumnya.";
const JS = "Variabel: prev (teks) dan json (hasil parse, atau null).";

export default function Inspector({ node, onChange, onRetype, step }) {
  const [tab, setTab] = useState("settings");
  const { form } = node.data;
  const set = (patch) => onChange({ form: { ...form, ...patch } });
  const templated = (key, props) => (
    <TemplateField value={form[key] ?? ""} onChange={(v) => set({ [key]: v })} {...props} />
  );
  const text = (key, props = {}) => (
    <input value={form[key] ?? ""} onChange={(e) => set({ [key]: e.target.value })} {...props} />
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
          {!node.data.isEntry && form.type !== "ForEach" && form.type !== "Parallel" && form.type !== "TryCatch" && form.type !== "While" && form.type !== "SubWorkflow" && (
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
            <>
              <CronField value={form.cron_expr} onChange={(cron_expr) => set({ cron_expr })} />
              <Field label="Jadwal terlewat" hint="Saat komputer mati atau tidur. Susulan jalan setelah Flow12 aktif lagi.">
                <select value={form.catch_up ?? "skip"} onChange={(e) => set({ catch_up: e.target.value })}>
                  <option value="skip">Lewati</option>
                  <option value="once">Jalankan sekali</option>
                  <option value="all">Jalankan semua (maks. 10)</option>
                </select>
              </Field>
            </>
          )}
          {form.type === "TriggerFileWatch" && (
            <>
              <Field as="div" label="Folder" hint="Output node ini: path file yang baru, berubah, atau terhapus.">
                {templated("path", { label: "Folder", placeholder: "~/Downloads", prev: false })}
              </Field>
              <Field label="Pola nama file" hint="Opsional, contoh: *.jpg">
                {text("pattern")}
              </Field>
            </>
          )}
          {form.type === "TriggerWebhook" && (
            <>
              <Field label="Nama jalur" hint="Huruf kecil, angka, - atau _ (maks. 40). Alamat: /hook/nama-jalur?key=KUNCI, metode POST. Output node ini: isi permintaan.">
                {text("path", { className: "mono", placeholder: "deploy" })}
              </Field>
              <Field label="Variable berisi kunci" hint={"Pilih variable rahasia yang berisi kunci webhook. Wajib. " + VAR_HINT}>
                <VarSelect value={form.secret_var} onChange={(secret_var) => set({ secret_var })} />
              </Field>
              <p className="note">Butuh akses jarak jauh menyala (server HTTP + tunnel) agar bisa dijangkau dari luar. Permintaan masuk dengan kunci salah ditolak. Maksimal 20 permintaan mengantre per jalur.</p>
            </>
          )}
          {form.type === "SubWorkflow" && <SubWorkflowFields node={node} onChange={onChange} />}
          {form.type === "TriggerManual" && (
            <p className="note">Workflow berjalan saat kamu menekan tombol Jalankan.</p>
          )}

          {form.type === "RunShellCommand" && (
            <>
              <Field label="Program" hint="Dijalankan langsung, bukan lewat shell. Untuk pipe pakai sh -c (Linux/macOS) atau cmd /C (Windows).">
                {text("command", { className: "mono", placeholder: "git" })}
              </Field>
              <Field as="div" label="Argumen (satu per baris)" hint={PREV}>
                {templated("argsText", { multiline: true, rows: 4, label: "Argumen" })}
              </Field>
              <Field as="div" label="Folder kerja" hint="Opsional.">
                {templated("working_dir", { label: "Folder kerja" })}
              </Field>
            </>
          )}
          {form.type === "ReadFile" && (
            <Field as="div" label="Path file" hint={PREV}>
              {templated("path", { label: "Path" })}
            </Field>
          )}
          {form.type.startsWith("Browser") && (
            <Field label="Profil browser" hint="Nama profil di Pengaturan → Browser AI.">
              {text("profile")}
            </Field>
          )}
          {form.type === "BrowserOpen" && (
            <Field as="div" label="Alamat" hint={PREV}>
              {templated("url", { label: "Alamat" })}
            </Field>
          )}
          {["BrowserClick", "BrowserType", "BrowserSelect", "BrowserWait"].includes(form.type) && (
            <Field as="div" label="Elemen" hint="Teks yang terlihat (mis. Kirim) atau selector CSS.">
              {templated("target", { label: "Elemen" })}
            </Field>
          )}
          {form.type === "BrowserType" && (
            <>
              <Field as="div" label="Isi" hint={PREV}>
                {templated("text", { multiline: true, rows: 3, label: "Isi" })}
              </Field>
              <label className="settings-check">
                <input type="checkbox" checked={form.submit ?? false} onChange={(e) => set({ submit: e.target.checked })} />
                <span className="field-label">Tekan Enter sesudahnya</span>
              </label>
            </>
          )}
          {form.type === "BrowserSelect" && (
            <Field as="div" label="Pilihan" hint="Teks pilihan seperti yang terlihat.">
              {templated("option", { label: "Pilihan" })}
            </Field>
          )}
          {form.type === "BrowserWait" && (
            <Field label="Batas tunggu (detik)" hint="1 sampai 600.">
              <input type="number" min="1" max="600" value={form.seconds ?? 30}
                onChange={(e) => set({ seconds: Math.min(600, Math.max(1, Math.floor(Number(e.target.value)) || 1)) })} />
            </Field>
          )}
          {form.type === "BrowserScreenshot" && (
            <Field as="div" label="Simpan ke" hint=".png atau .jpg. File lama ditimpa.">
              {templated("path", { label: "Path" })}
            </Field>
          )}
          {form.type === "Approval" && (
            <>
              <Field as="div" label="Pertanyaan" hint={PREV}>
                {templated("message", { multiline: true, rows: 3, label: "Pertanyaan" })}
              </Field>
              <Field label="Batas menunggu (menit)" hint="Lewat batas ini workflow gagal.">
                <input type="number" min="1" max="1440" value={form.minutes ?? 10}
                  onChange={(e) => set({ minutes: Math.min(1440, Math.max(1, Math.floor(Number(e.target.value)) || 1)) })} />
              </Field>
            </>
          )}
          {form.type === "BrowserRead" && (
            <Field label="Bagian halaman" hint="Selector CSS, opsional. Kosong = seluruh halaman.">
              {text("selector")}
            </Field>
          )}
          {form.type === "WriteFile" && (
            <>
              <Field as="div" label="Path file" hint="Menimpa file lama; folder dibuat otomatis.">
                {templated("path", { label: "Path" })}
              </Field>
              <Field as="div" label="Isi" hint={PREV}>
                {templated("content", { multiline: true, rows: 5, label: "Isi" })}
              </Field>
            </>
          )}
          {form.type === "ListFiles" && (
            <>
              <Field as="div" label="Folder" hint={PREV}>
                {templated("path", { label: "Path" })}
              </Field>
              <Field label="Pola nama file" hint="Opsional, contoh: *.pdf. Output: satu path per baris.">
                {text("pattern")}
              </Field>
            </>
          )}
          {form.type === "AppendFile" && (
            <>
              <Field as="div" label="Path file" hint="Dibuat kalau belum ada; folder dibuat otomatis.">
                {templated("path", { label: "Path" })}
              </Field>
              <Field as="div" label="Isi yang ditambahkan" hint={PREV}>
                {templated("content", { multiline: true, rows: 5, label: "Isi" })}
              </Field>
            </>
          )}
          {(form.type === "MoveFile" || form.type === "CopyFile") && (
            <>
              <Field as="div" label="Dari" hint={PREV}>
                {templated("from", { label: "Dari" })}
              </Field>
              <Field as="div" label="Ke" hint="Folder tujuan dibuat otomatis kalau belum ada.">
                {templated("to", { label: "Ke" })}
              </Field>
            </>
          )}
          {form.type === "DeleteFile" && (
            <>
              <Field as="div" label="Path file/folder" hint={PREV}>
                {templated("path", { label: "Path" })}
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
              <Field as="div"
                label="Jalur nilai"
                hint={
                  form.format === "csv"
                    ? "Format baris.kolom, dimulai dari 0 (tidak termasuk header). Contoh: 0.nama atau 0.2"
                    : "Dipisah titik, angka berarti index array. Contoh: items.0.name. Kosongkan untuk ambil semua."
                }
              >
                {templated("path", { label: "Jalur nilai", className: "mono", placeholder: form.format === "csv" ? "0.nama" : "items.0.name" })}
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
              <Field as="div" label="URL" hint={PREV}>
                {templated("url", { label: "URL" })}
              </Field>
              <Field as="div" label="Header (Nama: nilai, satu per baris)">{templated("headersText", { multiline: true, rows: 3, label: "Header" })}</Field>
              <Field as="div" label="Body" hint="Opsional. Output node: isi respons. Status bukan 2xx dianggap gagal.">
                {templated("body", { multiline: true, rows: 4, label: "Body" })}
              </Field>
            </>
          )}
          {form.type === "Condition" && (
            <Field as="div" label="Ekspresi JavaScript (true/false)" hint={`${JS} Data diteruskan apa adanya ke cabang.`}>
              {templated("expression", { multiline: true, rows: 4, label: "Ekspresi", vars: false })}
            </Field>
          )}
          {form.type === "Notify" && (
            <>
              <Field as="div" label="Judul" hint={PREV}>
                {templated("title", { label: "Judul" })}
              </Field>
              <Field as="div" label="Pesan" hint="Data dari node sebelumnya diteruskan apa adanya.">
                {templated("message", { multiline: true, rows: 3, label: "Pesan" })}
              </Field>
            </>
          )}
          {form.type === "SetVariable" && (
            <>
              <Field label="Nama variable" hint="Huruf, angka, _ (tidak diawali angka). Dibaca lagi lewat {{var.NAMA}}.">
                {text("name", { className: "mono", placeholder: "TERAKHIR_DIPROSES" })}
              </Field>
              <Field as="div" label="Nilai" hint="Disimpan sebagai plaintext. Ditolak kalau nama itu variable rahasia, atau nilainya mengandung isi rahasia. Data diteruskan apa adanya.">
                {templated("value", { multiline: true, rows: 3, label: "Nilai" })}
              </Field>
            </>
          )}
          {form.type === "TriggerSystemEvent" && (
            <>
              <Field label="Kejadian">
                <select value={form.event ?? "startup"} onChange={(e) => set({ event: e.target.value })}>
                  <option value="startup">Daemon Flow12 mulai</option>
                  <option value="battery_low">Baterai hampir habis</option>
                </select>
              </Field>
              {form.event === "battery_low" ? (
                <Field label="Batas baterai (%)" hint="Jalan sekali saat baterai turun ke batas ini tanpa dicas, lalu menunggu sampai baterai pulih. Dicek tiap 30 detik. Output: persen baterai.">
                  <input type="number" min="1" max="99" value={form.threshold ?? 20}
                    onChange={(e) => set({ threshold: e.target.value })} />
                </Field>
              ) : (
                <p className="note">Jalan sekali tiap daemon dinyalakan (mis. saat komputer menyala kalau Flow12 jalan otomatis). Mengubah workflow atau menonaktifkan lalu mengaktifkannya tidak memicu ulang.</p>
              )}
            </>
          )}
          {form.type === "Email" && (
            <>
              <Field label="Server SMTP" hint="Gmail: smtp.gmail.com, port 587.">
                <input className="mono" value={form.host ?? ""} onChange={(e) => set({ host: e.target.value })} />
              </Field>
              {(form.host ?? "").includes("gmail") && (
                <div>
                  <p className="field-hint">
                    Gmail butuh <b>App Password</b> (16 huruf), bukan sandi akunmu. Menunya tidak muncul di akun Google, jadi
                    buka lewat <span className="mono">myaccount.google.com/apppasswords</span>. Verifikasi 2 Langkah harus aktif.
                    Simpan kodenya sebagai variable rahasia di “Variable sandi”.
                  </p>
                  <button type="button" className="btn btn-small" onClick={() => api.open_app_password_page().catch(console.error)}>
                    Buka halaman App Password
                  </button>
                </div>
              )}
              <Field label="Port">
                <input type="number" min="1" max="65535" value={form.port ?? 587} onChange={(e) => set({ port: e.target.value })} />
              </Field>
              <Field label="Keamanan">
                <select value={form.security ?? "starttls"} onChange={(e) => set({ security: e.target.value })}>
                  <option value="starttls">STARTTLS (587)</option>
                  <option value="tls">TLS (465)</option>
                </select>
              </Field>
              <Field as="div" label="Username">{templated("username", { label: "Username", className: "mono" })}</Field>
              <Field label="Variable sandi" hint={VAR_HINT}>
                <VarSelect value={form.password_var} onChange={(password_var) => set({ password_var })} />
              </Field>
              <Field as="div" label="Dari (kosong = username)">{templated("from", { label: "Dari" })}</Field>
              <Field as="div" label="Kepada (pisahkan dengan koma)">{templated("to", { label: "Kepada" })}</Field>
              <Field as="div" label="Subjek">{templated("subject", { label: "Subjek" })}</Field>
              <Field as="div" label="Isi">{templated("body", { multiline: true, rows: 5, label: "Isi" })}</Field>
              <Field as="div" label="Lampiran (path, satu per baris)">{templated("attachments", { multiline: true, rows: 2, label: "Lampiran" })}</Field>
            </>
          )}
          {form.type === "DownloadFile" && (
            <>
              <Field as="div" label="URL">{templated("url", { label: "URL", className: "mono" })}</Field>
              <Field as="div" label="Simpan ke (path file)" hint="Sertakan nama file, mis. ~/Downloads/laporan.pdf">
                {templated("path", { label: "Path", className: "mono" })}
              </Field>
              <Field as="div" label="Header (Nama: nilai, satu per baris)">{templated("headersText", { multiline: true, rows: 2, label: "Header" })}</Field>
              <Field label="Batas ukuran (MB)">
                <input type="number" min="1" max="2048" value={form.max_mb ?? 200} onChange={(e) => set({ max_mb: e.target.value })} />
              </Field>
              <Field label="Timpa file yang sudah ada">
                <input type="checkbox" checked={form.overwrite ?? false} onChange={(e) => set({ overwrite: e.target.checked })} />
              </Field>
            </>
          )}
          {form.type === "Telegram" && (
            <>
              <Field label="Variable bot token" hint={VAR_HINT}>
                <VarSelect value={form.token_var} onChange={(token_var) => set({ token_var })} />
              </Field>
              <Field as="div" label="Chat ID" hint="Angka (atau @channel). Bukan rahasia, boleh memakai {{var.CHAT_ID}}.">
                {templated("chat_id", { label: "Chat ID", className: "mono", placeholder: "123456789" })}
              </Field>
              <Field as="div" label="Pesan" hint="Maks. 4096 karakter. Ditolak kalau mengandung isi variable rahasia. Data masuk diteruskan apa adanya.">
                {templated("text", { multiline: true, rows: 3, label: "Pesan" })}
              </Field>
            </>
          )}
          {form.type === "Discord" && (
            <>
              <Field label="Variable URL webhook" hint={"URL webhook Discord itu sendiri rahasia, jadi simpan sebagai variable rahasia. " + VAR_HINT}>
                <VarSelect value={form.webhook_var} onChange={(webhook_var) => set({ webhook_var })} />
              </Field>
              <Field as="div" label="Pesan" hint="Maks. 2000 karakter. @everyone dan @here dimatikan. Data masuk diteruskan apa adanya.">
                {templated("content", { multiline: true, rows: 3, label: "Pesan" })}
              </Field>
            </>
          )}
          {form.type === "Log" && (
            <Field as="div" label="Pesan" hint="Muncul di riwayat run. Data node sebelumnya diteruskan apa adanya; isi variable rahasia disensor.">
              {templated("message", { multiline: true, rows: 2, label: "Pesan" })}
            </Field>
          )}
          {form.type === "Template" && (
            <Field as="div" label="Template" hint="Bisa memakai {{prev.output}} dan {{var.NAMA}}. Hasilnya jadi data untuk node berikutnya.">
              {templated("template", { multiline: true, rows: 4, label: "Template" })}
            </Field>
          )}
          {form.type === "Regex" && (
            <>
              <Field label="Mode">
                <select value={form.mode ?? "find"} onChange={(e) => set({ mode: e.target.value })}>
                  <option value="find">Ambil cocokan pertama</option>
                  <option value="all">Ambil semua (array JSON)</option>
                  <option value="replace">Ganti</option>
                  <option value="test">Uji (true/false)</option>
                </select>
              </Field>
              <Field label="Pola" hint="Sintaks regex Rust (waktu linear, aman dari pola yang menggantung).">
                {text("pattern", { className: "mono", placeholder: "id: (\\d+)" })}
              </Field>
              {form.mode === "replace" ? (
                <Field label="Pengganti" hint="$1, $2 untuk isi grup.">
                  {text("replacement", { className: "mono" })}
                </Field>
              ) : form.mode === "test" ? null : (
                <Field label="Grup yang diambil" hint="0 = seluruh cocokan, 1 = grup pertama dan seterusnya.">
                  <input type="number" min="0" max="255" value={form.group ?? 0}
                    onChange={(e) => set({ group: e.target.value })} />
                </Field>
              )}
              <Field as="div" label="Teks sumber" hint="Kosongkan untuk memakai data dari node sebelumnya.">
                {templated("input", { label: "Teks sumber", className: "mono", placeholder: "{{prev.output}}" })}
              </Field>
            </>
          )}
          {form.type === "Archive" && (
            <>
              <Field label="Mode">
                <select value={form.mode ?? "zip"} onChange={(e) => set({ mode: e.target.value })}>
                  <option value="zip">Buat zip</option>
                  <option value="unzip">Ekstrak zip</option>
                </select>
              </Field>
              <Field as="div" label={form.mode === "unzip" ? "File zip" : "File atau folder sumber"}>
                {templated("source", { label: "Sumber", className: "mono", placeholder: "~/Documents/data" })}
              </Field>
              <Field as="div" label={form.mode === "unzip" ? "Folder tujuan" : "File zip hasil"} hint="Output node ini: path hasil. Batas 10.000 entri dan 2 GiB; entri yang mencoba keluar dari folder tujuan membatalkan ekstraksi.">
                {templated("dest", { label: "Tujuan", className: "mono", placeholder: form.mode === "unzip" ? "~/Documents/hasil" : "~/Backups/data.zip" })}
              </Field>
            </>
          )}
          {form.type === "Clipboard" && (
            <>
              <Field label="Mode">
                <select value={form.mode ?? "read"} onChange={(e) => set({ mode: e.target.value })}>
                  <option value="read">Baca clipboard</option>
                  <option value="write">Tulis ke clipboard</option>
                </select>
              </Field>
              {form.mode === "write" && (
                <Field as="div" label="Teks" hint="Ditolak kalau mengandung isi variable rahasia. Data masuk diteruskan apa adanya.">
                  {templated("text", { multiline: true, rows: 3, label: "Teks" })}
                </Field>
              )}
              <p className="note">Linux memakai wl-clipboard, xclip, atau xsel (salah satu harus terpasang) dan butuh sesi desktop yang aktif.</p>
            </>
          )}
          {form.type === "While" && (
            <>
              <Field label="Ulangi selama" hint="Ekspresi JavaScript true/false atas prev (dan json). Contoh: json.status !== &quot;selesai&quot;">
                {text("condition", { className: "mono", placeholder: "prev !== 'siap'" })}
              </Field>
              <Field label="Batas putaran" hint="1 sampai 1000. Kalau kondisi masih benar setelah batas ini, node gagal (bisa dibungkus Coba & tangani error).">
                <input type="number" min="1" max="1000" value={form.max_iterations ?? 100}
                  onChange={(e) => set({ max_iterations: e.target.value })} />
              </Field>
              <Field label="Jeda antarputaran (detik)" hint="0 sampai 3600.">
                <input type="number" min="0" max="3600" value={form.interval_secs ?? 0}
                  onChange={(e) => set({ interval_secs: e.target.value })} />
              </Field>
              <p className="note">
                Sambungkan jalur <strong>isi</strong> ke node yang diulang. Output akhir tiap putaran jadi data putaran berikutnya, dan hasil akhirnya diteruskan lewat <strong>lanjut</strong>. Node di jalur isi tidak boleh dipakai bersama jalur lain.
              </p>
            </>
          )}
          {form.type === "TryCatch" && (
            <p className="note">
              Sambungkan jalur <strong>coba</strong> ke node yang dijalankan lebih dulu. Kalau ada yang gagal, jalur <strong>kalau gagal</strong> berjalan dan menerima pesan error sebagai data, lalu alur lanjut lewat <strong>lanjut</strong> (eksekusi tetap dianggap berhasil). Tanpa jalur penanganan, error diabaikan dan pesannya diteruskan. Kalau jalur penanganan juga gagal, eksekusi gagal. Node tidak boleh dipakai bersama jalur lain.
            </p>
          )}
          {form.type === "Delay" && (
            <Field label="Lama tunggu (detik)" hint="0 sampai 3600 (1 jam). Data dari node sebelumnya diteruskan apa adanya.">
              <input type="number" min="0" max="3600" value={form.seconds ?? 0}
                onChange={(e) => set({ seconds: Math.min(3600, Math.max(0, Math.floor(Number(e.target.value)) || 0)) })} />
            </Field>
          )}
          {form.type === "Switch" && (
            <>
              <Field as="div" label="Ekspresi JavaScript (hasilnya teks)" hint={`${JS} Hasil non-teks diubah jadi JSON, lalu dicocokkan persis dengan nilai jalur.`}>
                {templated("expression", { multiline: true, rows: 3, label: "Ekspresi", vars: false })}
              </Field>
              <Field label="Nilai jalur (satu per baris)" hint="Tiap baris jadi satu jalur keluar di kartu node, urut dari atas. Kalau tidak ada yang cocok, alur lewat jalur lainnya. Data diteruskan utuh.">
                <textarea className="mono" rows={4} value={form.casesText ?? ""} onChange={(e) => set({ casesText: e.target.value })} />
              </Field>
            </>
          )}
          {form.type === "ForEach" && (
            <>
              <Field label="Berapa item sekaligus" hint="1 = satu per satu, berurutan. Lebih dari 1 = beberapa item diproses bersamaan di thread terpisah (maksimal 16).">
                <input type="number" min="1" max="16" value={form.concurrency ?? 1}
                  onChange={(e) => set({ concurrency: clampConcurrency(e.target.value) })} />
              </Field>
              <p className="note">
                Sambungkan jalur <strong>isi</strong> ke node yang dijalankan untuk tiap item (data masuk berupa array JSON, atau satu item per baris). Node di dalam jalur itu menerima item sebagai data. Jalur <strong>lanjut</strong> berjalan setelah semua item selesai dan menerima array JSON berisi hasil akhir tiap item. Satu item gagal = ForEach gagal. Node di jalur isi tidak boleh dipakai bersama jalur lain.
              </p>
            </>
          )}
          {form.type === "Parallel" && (
            <>
              <Field label="Jumlah jalur" hint="2 sampai 8. Tiap jalur berjalan di thread sendiri dan menerima data yang sama.">
                <input type="number" min="2" max="8" value={form.count ?? 2}
                  onChange={(e) => set({ count: parallelCount({ count: e.target.value }) })} />
              </Field>
              <p className="note">
                Jalur <strong>lanjut</strong> berjalan setelah semua jalur selesai dan menerima array JSON berisi hasil akhir tiap jalur (urut sesuai nomor jalur). Kalau satu jalur gagal, jalur lain tetap diselesaikan, lalu node ini gagal. Node di satu jalur tidak boleh dipakai bersama jalur lain.
              </p>
            </>
          )}
          {form.type === "Transform" && (
            <>
              <Field label="Bahasa">
                <select value={form.language ?? "javascript"} onChange={(e) => set({ language: e.target.value })}>
                  <option value="javascript">JavaScript</option>
                  <option value="python">Python 3</option>
                </select>
              </Field>
              <Field as="div"
                label={form.language === "python" ? "Skrip Python" : "Ekspresi JavaScript"}
                hint={
                  form.language === "python"
                    ? "Tersedia prev (teks) dan json (hasil parse, atau None). Baris terakhir jadi hasil. Butuh Python 3 terpasang; batas waktu 60 detik."
                    : `${JS} Hasil non-teks diubah jadi JSON.`
                }
              >
                {templated("expression", { multiline: true, rows: 4, label: "Ekspresi", vars: false })}
              </Field>
            </>
          )}
        </div>
      )}
    </div>
  );
}
