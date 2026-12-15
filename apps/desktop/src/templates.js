// Contoh workflow siap pakai. Semuanya hanya memakai folder home (~) dan tidak
// merusak apa pun. Contoh yang berjalan otomatis dibuat nonaktif sampai user mengaktifkannya.

const n = (id, label, kind, next, x, y = 120) => ({
  id,
  label,
  kind,
  next: next ?? null,
  position: { x, y },
});

export const TEMPLATES = [
  {
    title: "Halo Flow12",
    badge: "Coba dulu",
    desc: "Membuat file teks sapaan di folder home. Cara tercepat untuk memastikan semuanya jalan.",
    enabled: true,
    entry: "n1",
    nodes: [
      n("n1", "Manual", { type: "TriggerManual" }, "n2", 40),
      n("n2", "Buat sapaan", { type: "Transform", expression: "'Halo dari Flow12!'" }, "n3", 320),
      n("n3", "Simpan ke file", { type: "WriteFile", path: "~/flow12-halo.txt", content: "{{prev.output}}" }, null, 600),
    ],
  },
  {
    title: "Cek situs hidup",
    badge: "Cabang ya/tidak",
    desc: "Mengambil sebuah situs lalu menulis hasilnya ke file yang berbeda, tergantung berhasil atau tidak.",
    enabled: true,
    entry: "n1",
    nodes: [
      n("n1", "Manual", { type: "TriggerManual" }, "n2", 40, 160),
      n("n2", "Ambil situs", { type: "HttpRequest", url: "https://example.com", method: "GET", headers: {}, body: null }, "n3", 320, 160),
      n("n3", "Ada isinya?", { type: "Condition", expression: "prev.includes('Example Domain')", on_true: "n4", on_false: "n5" }, null, 600, 160),
      n("n4", "Catat hidup", { type: "WriteFile", path: "~/situs-hidup.txt", content: "Situs hidup" }, null, 900, 60),
      n("n5", "Catat mati", { type: "WriteFile", path: "~/situs-mati.txt", content: "Situs bermasalah" }, null, 900, 260),
    ],
  },
  {
    title: "Proses banyak item bersamaan",
    badge: "Multi-thread",
    desc: "Tiga item diolah sekaligus (masing-masing menunggu 2 detik), hasilnya ditulis ke file. Coba ubah \"Berapa item sekaligus\" jadi 1 dan lihat bedanya.",
    enabled: true,
    entry: "n1",
    nodes: [
      n("n1", "Manual", { type: "TriggerManual" }, "n2", 40, 120),
      n("n2", "Daftar item", { type: "Transform", expression: "JSON.stringify(['apel', 'jeruk', 'mangga'])" }, "n3", 320, 120),
      n("n3", "Ulangi tiap item", { type: "ForEach", body: "n4", concurrency: 3 }, "n6", 600, 120),
      n("n4", "Tunggu", { type: "Delay", seconds: 2 }, "n5", 600, 320),
      n("n5", "Huruf besar", { type: "Transform", expression: "prev.toUpperCase()" }, null, 880, 320),
      n("n6", "Simpan hasil", { type: "WriteFile", path: "~/flow12-buah.txt", content: "{{prev.output}}" }, null, 900, 120),
    ],
  },
  {
    title: "Daftar unduhan tiap pagi",
    badge: "Terjadwal",
    desc: "Hari kerja jam 9 pagi, mencatat isi folder Downloads ke sebuah file. Nonaktif sampai kamu aktifkan.",
    enabled: false,
    entry: "n1",
    nodes: [
      n("n1", "Jadwal", { type: "TriggerSchedule", cron_expr: "0 9 * * 1-5" }, "n2", 40),
      n("n2", "Daftar Downloads", { type: "ListFiles", path: "~/Downloads", pattern: null }, "n3", 320),
      n("n3", "Simpan daftar", { type: "WriteFile", path: "~/daftar-unduhan.txt", content: "{{prev.output}}" }, null, 600),
    ],
  },
  {
    title: "Catat file baru di Downloads",
    badge: "Pantau folder",
    desc: "Setiap ada file baru atau berubah di Downloads, namanya dicatat. Nonaktif sampai kamu aktifkan.",
    enabled: false,
    entry: "n1",
    nodes: [
      n("n1", "Pantau Downloads", { type: "TriggerFileWatch", path: "~/Downloads", pattern: null }, "n2", 40),
      n("n2", "Susun catatan", { type: "Transform", expression: "'File baru atau berubah:\\n' + prev" }, "n3", 320),
      n("n3", "Simpan catatan", { type: "WriteFile", path: "~/file-baru.txt", content: "{{prev.output}}" }, null, 600),
    ],
  },
];
