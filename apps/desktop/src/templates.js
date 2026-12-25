// Templat workflow siap pakai, dari yang termudah ke yang paling rumit. Teks
// berawalan GANTI_ harus diisi dulu oleh user. Yang otomatis atau butuh isian
// dibuat nonaktif, dan tidak ada templat yang menghapus file.

const n = (id, label, kind, next, x, y = 160) => ({ id, label, kind, next: next ?? null, position: { x, y } });
const manual = (next) => n("n1", "Manual", { type: "TriggerManual" }, next, 40);
const js = (expression) => ({ type: "Transform", expression });
const http = (url) => ({ type: "HttpRequest", url, method: "GET", headers: {}, body: null });
const append = (path, content) => ({ type: "AppendFile", path, content });

const telegram = (text) => ({ type: "Telegram", token_var: "GANTI_VARIABLE_TOKEN", chat_id: "GANTI_CHAT_ID", text });

// Satu situs di templat pemantau banyak situs: cek, lalu tulis hidup atau mati.
const site = (i, y) => [
  n(`t${i}`, `Situs ${i}`, { type: "TryCatch", body: `h${i}`, on_error: `x${i}` }, null, 600, y),
  n(`h${i}`, `Cek situs ${i}`, http(`GANTI_URL_${i}`), `ok${i}`, 880, y),
  n(`ok${i}`, "Hidup", js(`'Situs ${i}: hidup'`), null, 1160, y),
  n(`x${i}`, "Mati", js(`'Situs ${i}: MATI, ' + prev`), null, 880, y + 110),
];

// Satu jenis file di templat perapi Downloads: ambil nama file, lalu pindahkan.
const sorter = (key, label, folder, y) => [
  n(`${key}1`, `Nama ${label}`, js("prev.split(/[\\\\/]/).pop()"), `${key}2`, 1160, y),
  n(`${key}2`, `Pindah ke ${folder}`, { type: "MoveFile", from: "{{var.FILE_UNDUHAN}}", to: `~/${folder}/{{prev.output}}` }, null, 1440, y),
];

export const TEMPLATES = [
  {
    title: "Catat clipboard",
    badge: "Termudah",
    desc: "Sekali jalan, isi clipboard ditambahkan ke ~/catatan-clipboard.txt.",
    enabled: true,
    entry: "n1",
    nodes: [
      manual("n2"),
      n("n2", "Baca clipboard", { type: "Clipboard", mode: "read", text: "" }, "n3", 320),
      n("n3", "Tambah ke catatan", append("~/catatan-clipboard.txt", "{{prev.output}}\n"), null, 600),
    ],
  },
  {
    title: "Backup folder harian",
    badge: "Terjadwal",
    desc: "Tiap jam 8 malam, folder dikompres ke zip bernama tanggal. Ganti GANTI_FOLDER dulu.",
    enabled: false,
    entry: "n1",
    nodes: [
      n("n1", "Tiap jam 20.00", { type: "TriggerSchedule", cron_expr: "0 20 * * *" }, "n2", 40),
      n("n2", "Tanggal hari ini", js("new Date().toISOString().slice(0, 10)"), "n3", 320),
      n("n3", "Kompres folder", { type: "Archive", mode: "zip", source: "GANTI_FOLDER", dest: "~/flow12-backup/{{prev.output}}.zip" }, null, 600),
    ],
  },
  {
    title: "Pantau situs",
    badge: "Tangani error",
    desc: "Tiap 10 menit cek satu situs. Kalau mati, muncul notifikasi dan dicatat. Ganti GANTI_URL dulu.",
    enabled: false,
    entry: "n1",
    nodes: [
      n("n1", "Tiap 10 menit", { type: "TriggerSchedule", cron_expr: "*/10 * * * *" }, "n2", 40),
      n("n2", "Coba akses", { type: "TryCatch", body: "n3", on_error: "n4" }, null, 320),
      n("n3", "Buka situs", http("GANTI_URL"), null, 600, 60),
      n("n4", "Catat", append("~/situs-mati.log", "{{prev.output}}\n"), "n5", 600, 260),
      n("n5", "Beri tahu", { type: "Notify", title: "Situs bermasalah", message: "Cek ~/situs-mati.log" }, null, 880, 260),
    ],
  },
  {
    title: "Rapikan Downloads",
    badge: "Memindahkan file",
    desc: "File baru di Downloads dipindah ke Pictures, Documents, atau Videos sesuai jenisnya. File benar-benar dipindahkan.",
    enabled: false,
    entry: "n1",
    nodes: [
      n("n1", "Pantau Downloads", { type: "TriggerFileWatch", path: "~/Downloads", pattern: null }, "n2", 40),
      n("n2", "Daftar file", js("JSON.stringify(prev.split('\\n').filter(Boolean))"), "n3", 320),
      n("n3", "Tiap file", { type: "ForEach", body: "n4", concurrency: 1 }, null, 600),
      n("n4", "Ingat lokasi", { type: "SetVariable", name: "FILE_UNDUHAN", value: "{{prev.output}}" }, "n5", 600, 340),
      n(
        "n5",
        "Jenis file",
        {
          type: "Switch",
          expression:
            "/\\.(jpe?g|png|gif|webp)$/i.test(prev) ? 'gambar' : /\\.(pdf|docx?|xlsx?|pptx?|txt)$/i.test(prev) ? 'dokumen' : /\\.(mp4|mkv|webm|mov)$/i.test(prev) ? 'video' : 'lain'",
          cases: [
            { value: "gambar", next: "g1" },
            { value: "dokumen", next: "d1" },
            { value: "video", next: "v1" },
          ],
          default: null,
        },
        null,
        880,
        340,
      ),
      ...sorter("g", "gambar", "Pictures", 220),
      ...sorter("d", "dokumen", "Documents", 340),
      ...sorter("v", "video", "Videos", 460),
    ],
  },
  {
    title: "Lapor komputer ke Telegram",
    badge: "Terminal + Telegram",
    desc: "Saat daemon mulai, kirim status disk ke Telegram (Linux/macOS). Isi GANTI_VARIABLE_TOKEN dan GANTI_CHAT_ID.",
    enabled: false,
    entry: "n1",
    nodes: [
      n("n1", "Saat mulai", { type: "TriggerSystemEvent", event: "startup", threshold: 20 }, "n2", 40),
      n("n2", "Cek disk", { type: "RunShellCommand", command: "df", args: ["-h"], working_dir: null }, "n3", 320),
      n("n3", "Susun laporan", { type: "Template", template: "Komputer menyala.\n\n{{prev.output}}" }, "n4", 600),
      n("n4", "Kirim", telegram("{{prev.output}}"), null, 880),
    ],
  },
  {
    title: "Pemantau banyak situs",
    badge: "Paralel + Discord",
    desc: "Tiga situs dicek bersamaan, hasilnya jadi satu ringkasan di Discord. Isi GANTI_URL_1 sampai 3 dan GANTI_VARIABLE_WEBHOOK.",
    enabled: false,
    entry: "n1",
    nodes: [
      n("n1", "Tiap jam", { type: "TriggerSchedule", cron_expr: "0 * * * *" }, "n2", 40),
      n("n2", "Cek bersamaan", { type: "Parallel", branches: ["t1", "t2", "t3"] }, "n3", 320),
      n("n3", "Susun ringkasan", js("JSON.parse(prev).join('\\n')"), "n4", 320, 20),
      n("n4", "Kirim ke Discord", { type: "Discord", webhook_var: "GANTI_VARIABLE_WEBHOOK", content: "{{prev.output}}" }, null, 600, 20),
      ...site(1, 160),
      ...site(2, 400),
      ...site(3, 640),
    ],
  },
  {
    title: "Pusat kendali jarak jauh",
    badge: "Ekstrem",
    desc: "Kirim status, backup, atau file lewat webhook, hasilnya dibalas ke Telegram (Linux/macOS). Isi semua GANTI_ dulu.",
    enabled: false,
    entry: "n1",
    nodes: [
      n("n1", "Terima perintah", { type: "TriggerWebhook", path: "kendali", secret_var: "GANTI_VARIABLE_KUNCI" }, "n2", 40),
      n("n2", "Jalankan dengan aman", { type: "TryCatch", body: "n3", on_error: "e1" }, "n4", 320),
      n(
        "n3",
        "Perintah apa?",
        {
          type: "Switch",
          expression: "prev.trim().toLowerCase()",
          cases: [
            { value: "status", next: "s1" },
            { value: "backup", next: "b1" },
            { value: "file", next: "f1" },
          ],
          default: "u1",
        },
        null,
        320,
        340,
      ),
      n("s1", "Status disk dan uptime", { type: "Parallel", branches: ["s2", "s3"] }, "s4", 600, 280),
      n("s2", "Disk", { type: "RunShellCommand", command: "df", args: ["-h"], working_dir: null }, null, 880, 250),
      n("s3", "Uptime", { type: "RunShellCommand", command: "uptime", args: [], working_dir: null }, null, 880, 350),
      n("s4", "Gabung status", js("JSON.parse(prev).join('\\n')"), null, 1160, 280),
      n("b1", "Nama backup", js("new Date().toISOString().slice(0, 10)"), "b2", 600, 450),
      n("b2", "Kompres", { type: "Archive", mode: "zip", source: "GANTI_FOLDER", dest: "~/flow12-backup/{{prev.output}}.zip" }, "b3", 880, 450),
      n("b3", "Laporan backup", { type: "Template", template: "Backup selesai: {{prev.output}}" }, null, 1160, 450),
      n("f1", "Daftar file", { type: "ListFiles", path: "GANTI_FOLDER", pattern: null }, null, 600, 560),
      n("u1", "Tidak dikenal", js("'Perintah tidak dikenal. Pakai: status, backup, atau file.'"), null, 600, 660),
      n("e1", "Gagal", { type: "Template", template: "Perintah gagal: {{prev.output}}" }, null, 320, 520),
      n("n4", "Balas", telegram("{{prev.output}}"), "n5", 600),
      n("n5", "Catat riwayat", append("~/flow12-kendali.log", "{{prev.output}}\n"), null, 880),
    ],
  },
];
