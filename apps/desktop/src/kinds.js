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
  RunShellCommand: {
    title: "Jalankan program",
    group: "action",
    icon: "terminal",
    desc: "Menjalankan program di komputermu",
    blank: () => ({ command: "", argsText: "", working_dir: "" }),
  },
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
};

export const TRIGGERS = Object.keys(KINDS).filter((k) => KINDS[k].group === "trigger");
export const PALETTE = [
  ["Aksi", Object.keys(KINDS).filter((k) => KINDS[k].group === "action")],
  ["Logika", Object.keys(KINDS).filter((k) => KINDS[k].group === "logic")],
];

/** Ringkasan satu baris untuk kartu node. */
export function summary(form) {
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
