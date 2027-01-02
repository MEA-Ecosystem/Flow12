// Jenis node: nama tampilan, kategori, ikon, deskripsi singkat, dan nilai awal formulir.
// Kategori menentukan warna di UI: trigger/action = biru (interaksi), logic = kuning.

export const KINDS = {
  TriggerManual: {
    title: "Manual",
    group: "trigger",
    icon: "bolt",
    desc: "Jalan saat kamu menekan Jalankan",
    blank: () => ({}),
  },
  TriggerSchedule: {
    title: "Jadwal",
    group: "trigger",
    icon: "clock",
    desc: "Jalan otomatis pada jam tertentu",
    blank: () => ({ cron_expr: "0 9 * * *" }),
  },
  TriggerFileWatch: {
    title: "Pantau folder",
    group: "trigger",
    icon: "folderEye",
    desc: "Jalan saat ada file baru atau berubah",
    blank: () => ({ path: "", pattern: "" }),
  },
  TriggerWebhook: {
    title: "Webhook",
    group: "trigger",
    icon: "globe",
    desc: "Jalan saat ada permintaan POST masuk (pakai kunci rahasia)",
    blank: () => ({ path: "", secret_var: "" }),
  },
  TriggerSystemEvent: {
    title: "Kejadian sistem",
    group: "trigger",
    icon: "power",
    desc: "Jalan saat daemon mulai atau baterai hampir habis",
    blank: () => ({ event: "startup", threshold: 20 }),
  },
  RunShellCommand: {
    title: "Jalankan program",
    group: "action",
    icon: "terminal",
    desc: "Menjalankan program di komputermu",
    blank: () => ({ command: "", argsText: "", working_dir: "" }),
  },
  BrowserOpen: { title: "Buka halaman", group: "action", icon: "globe", desc: "Membuka alamat di browser AI", blank: () => ({ profile: "", url: "https://" }) },
  BrowserClick: { title: "Klik di halaman", group: "action", icon: "globe", desc: "Mengklik tombol atau link", blank: () => ({ profile: "", target: "" }) },
  BrowserType: { title: "Isi form", group: "action", icon: "globe", desc: "Mengisi kolom di halaman", blank: () => ({ profile: "", target: "", text: "{{prev.output}}", submit: false }) },
  BrowserRead: { title: "Ambil teks halaman", group: "action", icon: "globe", desc: "Membaca teks dari halaman", blank: () => ({ profile: "", selector: "" }) },
  BrowserSelect: { title: "Pilih dropdown", group: "action", icon: "globe", desc: "Memilih isi dropdown", blank: () => ({ profile: "", target: "", option: "" }) },
  BrowserWait: { title: "Tunggu elemen", group: "action", icon: "globe", desc: "Menunggu teks atau elemen muncul", blank: () => ({ profile: "", target: "", seconds: 30 }) },
  BrowserScreenshot: { title: "Simpan screenshot", group: "action", icon: "globe", desc: "Menyimpan gambar halaman ke file", blank: () => ({ profile: "", path: "~/Pictures/flow12.png" }) },
  Approval: { title: "Tunggu persetujuan", group: "action", icon: "bolt", desc: "Berhenti sampai kamu menyetujui", blank: () => ({ message: "Lanjutkan?", minutes: 10 }) },
  ReadFile: { title: "Baca file", group: "action", icon: "fileRead", desc: "Mengambil isi sebuah file", blank: () => ({ path: "" }) },
  WriteFile: {
    title: "Tulis file",
    group: "action",
    icon: "fileWrite",
    desc: "Menulis teks ke sebuah file",
    blank: () => ({ path: "", content: "{{prev.output}}" }),
  },
  ListFiles: {
    title: "Daftar file",
    group: "action",
    icon: "list",
    desc: "Mendaftar file di dalam folder",
    blank: () => ({ path: "", pattern: "" }),
  },
  AppendFile: {
    title: "Tambah ke file",
    group: "action",
    icon: "filePlus",
    desc: "Menambahkan teks ke akhir file",
    blank: () => ({ path: "", content: "{{prev.output}}" }),
  },
  MoveFile: {
    title: "Pindahkan file",
    group: "action",
    icon: "move",
    desc: "Memindahkan atau mengganti nama file/folder",
    blank: () => ({ from: "", to: "" }),
  },
  CopyFile: {
    title: "Salin file",
    group: "action",
    icon: "copy",
    desc: "Menyalin file atau folder ke lokasi lain",
    blank: () => ({ from: "", to: "" }),
  },
  DeleteFile: {
    title: "Hapus file",
    group: "action",
    icon: "trash",
    desc: "Menghapus file atau folder",
    blank: () => ({ path: "", recursive: false }),
  },
  Query: {
    title: "Ambil nilai (JSON/CSV)",
    group: "action",
    icon: "filterSearch",
    desc: "Mengambil satu nilai dari data JSON atau CSV",
    blank: () => ({ format: "json", path: "" }),
  },
  HttpRequest: {
    title: "Permintaan HTTP",
    group: "action",
    icon: "globe",
    desc: "Memanggil alamat web",
    blank: () => ({ url: "https://", method: "GET", headersText: "", body: "" }),
  },
  Notify: {
    title: "Notifikasi",
    group: "action",
    icon: "info",
    desc: "Menampilkan notifikasi di desktop",
    blank: () => ({ title: "Flow12", message: "{{prev.output}}" }),
  },
  SetVariable: {
    title: "Simpan variable",
    group: "action",
    icon: "key",
    desc: "Menulis nilai ke variable plaintext untuk dipakai lagi",
    blank: () => ({ name: "", value: "{{prev.output}}" }),
  },
  Log: {
    title: "Catat",
    group: "action",
    icon: "list",
    desc: "Menulis pesan ke riwayat run untuk debug, data tidak berubah",
    blank: () => ({ message: "{{prev.output}}" }),
  },
  Regex: {
    title: "Regex",
    group: "logic",
    icon: "search",
    desc: "Cari, ambil, atau ganti teks dengan pola regex",
    blank: () => ({ mode: "find", pattern: "", replacement: "", group: 0, input: "" }),
  },
  Template: {
    title: "Susun teks",
    group: "logic",
    icon: "pencil",
    desc: "Menyusun teks dari template dan variable tanpa skrip",
    blank: () => ({ template: "{{prev.output}}" }),
  },
  Archive: {
    title: "Zip / Ekstrak",
    group: "action",
    icon: "download",
    desc: "Mengompres file atau folder ke zip, atau mengekstrak zip",
    blank: () => ({ mode: "zip", source: "", dest: "" }),
  },
  Clipboard: {
    title: "Clipboard",
    group: "action",
    icon: "copy",
    desc: "Membaca atau menulis clipboard sistem",
    blank: () => ({ mode: "read", text: "{{prev.output}}" }),
  },
  While: {
    title: "Ulangi selama",
    group: "logic",
    icon: "restore",
    desc: "Mengulang jalur selama kondisi benar (mis. polling status)",
    blank: () => ({ condition: "", max_iterations: 100, interval_secs: 0 }),
  },
  Email: {
    title: "Kirim email",
    group: "action",
    icon: "upload",
    desc: "Mengirim email lewat SMTP, bisa dengan lampiran",
    blank: () => ({ host: "smtp.gmail.com", port: 587, security: "starttls", username: "", password_var: "", from: "", to: "", subject: "", body: "{{prev.output}}", attachments: "" }),
  },
  DownloadFile: {
    title: "Unduh file",
    group: "action",
    icon: "download",
    desc: "Mengunduh file dari URL ke komputer",
    blank: () => ({ url: "", path: "", headers: {}, headersText: "", overwrite: false, max_mb: 200 }),
  },
  Telegram: {
    title: "Telegram",
    group: "action",
    icon: "upload",
    desc: "Mengirim pesan lewat bot Telegram (token dari variable)",
    blank: () => ({ token_var: "", chat_id: "", text: "{{prev.output}}" }),
  },
  Discord: {
    title: "Discord",
    group: "action",
    icon: "sparkle",
    desc: "Mengirim pesan ke webhook Discord (URL dari variable)",
    blank: () => ({ webhook_var: "", content: "{{prev.output}}" }),
  },
  Condition: {
    title: "Kondisi",
    group: "logic",
    icon: "branch",
    desc: "Bercabang ke jalur ya atau tidak",
    blank: () => ({ expression: "prev.length > 0" }),
  },
  Transform: {
    title: "Olah data",
    group: "logic",
    icon: "braces",
    desc: "Mengubah data dengan JavaScript atau Python",
    blank: () => ({ expression: "prev.trim()", language: "javascript" }),
  },
  Switch: {
    title: "Pilih jalur",
    group: "logic",
    icon: "branch",
    desc: "Bercabang ke banyak jalur sesuai sebuah nilai",
    blank: () => ({ expression: "prev", casesText: "a\nb" }),
  },
  ForEach: {
    title: "Ulangi tiap item",
    group: "logic",
    icon: "list",
    desc: "Menjalankan satu jalur untuk setiap item, boleh bersamaan",
    blank: () => ({ concurrency: 1 }),
  },
  Parallel: {
    title: "Jalankan bersamaan",
    group: "logic",
    icon: "workflows",
    desc: "Beberapa jalur berjalan sekaligus, lalu digabung",
    blank: () => ({ count: 2 }),
  },
  TryCatch: {
    title: "Coba & tangani error",
    group: "logic",
    icon: "bug",
    desc: "Kalau jalur coba gagal, jalankan jalur penanganan dan lanjut",
    blank: () => ({}),
  },
  SubWorkflow: {
    title: "Jalankan workflow",
    group: "logic",
    icon: "folder",
    desc: "Menjalankan workflow lain sebagai satu langkah",
    blank: () => ({ workflow_id: "" }),
  },
  Delay: {
    title: "Tunggu",
    group: "logic",
    icon: "clock",
    desc: "Berhenti sebentar sebelum lanjut",
    blank: () => ({ seconds: 5 }),
  },
};

export const TRIGGERS = Object.keys(KINDS).filter((k) => KINDS[k].group === "trigger");
export const PALETTE = [
  ["Aksi", Object.keys(KINDS).filter((k) => KINDS[k].group === "action")],
  ["Logika", Object.keys(KINDS).filter((k) => KINDS[k].group === "logic")],
];

/** Nilai-nilai cabang Pilih jalur: satu per baris, baris kosong diabaikan. */
export const caseValues = (text) =>
  (text ?? "")
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");

export const parallelCount = (form) => Math.min(8, Math.max(2, Math.floor(Number(form.count)) || 2));
export const clampConcurrency = (value) => Math.min(16, Math.max(1, Math.floor(Number(value)) || 1));

/**
 * Jalur keluar sebuah node, urut dari atas ke bawah: [{ id, label }].
 * `id` adalah nama handle di kanvas dan kunci sambungan saat disimpan
 * (lihat convert.js). Node biasa hanya punya satu jalur "out".
 */
export function outputsOf(form) {
  switch (form.type) {
    case "Condition":
      return [
        { id: "true", label: "ya" },
        { id: "false", label: "tidak" },
      ];
    case "Switch":
      return [
        ...caseValues(form.casesText).map((value, i) => ({ id: `c${i}`, label: value })),
        { id: "default", label: "lainnya" },
      ];
    case "ForEach":
      return [
        { id: "body", label: "isi" },
        { id: "out", label: "lanjut" },
      ];
    case "While":
      return [
        { id: "body", label: "isi" },
        { id: "out", label: "lanjut" },
      ];
    case "TryCatch":
      return [
        { id: "body", label: "coba" },
        { id: "on_error", label: "kalau gagal" },
        { id: "out", label: "lanjut" },
      ];
    case "Parallel":
      return [
        ...Array.from({ length: parallelCount(form) }, (_, i) => ({ id: `b${i}`, label: `jalur ${i + 1}` })),
        { id: "out", label: "lanjut" },
      ];
    default:
      return [{ id: "out", label: "" }];
  }
}

/** Ringkasan kartu node SubWorkflow: nama workflow aslinya saat ini (bukan salinan). */
export function subWorkflowSummary(form, child) {
  if (!form.workflow_id) return "belum memilih workflow";
  return child ? child.name : "workflow tidak ditemukan";
}

/** Ringkasan satu baris untuk kartu node. */
export function summary(form) {
  if (form.type === "Delay") return `${Number(form.seconds) || 0} detik`;
  if (form.type === "ForEach") return clampConcurrency(form.concurrency) > 1 ? `${clampConcurrency(form.concurrency)} item sekaligus` : "satu per satu";
  if (form.type === "Parallel") return `${parallelCount(form)} jalur sekaligus`;
  if (form.type === "TriggerWebhook") return form.path ? `/hook/${form.path}` : "";
  if (form.type === "Notify") return form.title || "";
  if (form.type === "SetVariable") return form.name || "";
  if (form.type === "TryCatch") return "coba, lalu tangani error";
  if (form.type === "TriggerSystemEvent") return form.event === "battery_low" ? `baterai ≤ ${form.threshold}%` : "saat daemon mulai";
  if (form.type === "Email") return form.to ? `ke ${form.to}` : "";
  if (form.type === "Telegram") return form.chat_id ? `chat ${form.chat_id}` : "";
  if (form.type === "Discord") return form.webhook_var || "";
  if (form.type === "While") return form.condition ? `selama ${form.condition}` : "";
  if (form.type === "Regex") return form.pattern || "";
  if (form.type === "Log") return form.message || "";
  if (form.type === "Archive") return form.mode === "unzip" ? "ekstrak zip" : "buat zip";
  if (form.type === "Clipboard") return form.mode === "write" ? "tulis" : "baca";
  const text =
    form.cron_expr ||
    form.command ||
    form.url ||
    form.path ||
    form.from ||
    form.expression ||
    "";
  return text.split("\n")[0];
}
