import { useEffect } from "react";

export default function About({ onClose }) {
  useEffect(() => {
    const onKey = (e) => e.key === "Escape" && !document.querySelector(".drawer, .daemon-pop") && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="settings-page" aria-label="Tentang">
      <div className="settings-wrap about">
        <h1>Tentang</h1>
        <section>
          <h2>Flow12</h2>
          <p>Otomatisasi yang jalan di komputermu sendiri. Bagian dari MEA Ecosystem.</p>
          <button onClick={() => window.dispatchEvent(new Event("flow12:check-update"))}>Cek pembaruan</button>
        </section>
        <section>
          <h2>Ikon tray (opsional)</h2>
          <p>Untuk melihat status daemon dan menjalankan workflow tanpa membuka jendela. Flow12 tetap bisa dipakai tanpanya.</p>
          <h3>Memunculkan</h3>
          <p>Nyalakan <b>Tampilkan ikon tray</b> di Pengaturan. Kalau belum kelihatan:</p>
          <ul>
            <li><b>Zorin OS:</b> aktifkan ekstensinya lewat Terminal, lalu buka ulang Flow12.
              <code>{"gnome-extensions enable zorin-appindicator@zorinos.com\npkill -f flow12-desktop\nflow12-desktop"}</code>
              <small>Perintah kedua ikut menghentikan daemon; membuka Flow12 lagi menyalakannya kembali. Menutup Terminal bisa ikut menutup aplikasi, jadi boleh juga dibuka dari menu aplikasi.</small>
            </li>
            <li><b>Ubuntu:</b> sama, dengan nama ekstensi berikut.
              <code>gnome-extensions enable ubuntu-appindicators@ubuntu.com</code>
            </li>
            <li><b>Windows:</b> cek panah ^ di taskbar, lalu seret ikon Flow12 keluar.</li>
            <li><b>macOS:</b> ikonnya ada di menu bar.</li>
          </ul>
          <h3>Menonaktifkan</h3>
          <p>Matikan <b>Tampilkan ikon tray</b> di Pengaturan. Hanya ikon Flow12 yang hilang, daemon tetap jalan.</p>
          <p>Mematikan ekstensi akan menyembunyikan ikon tray <b>semua aplikasi</b>. Ganti nama ekstensinya kalau pakai Ubuntu.</p>
          <code>gnome-extensions disable zorin-appindicator@zorinos.com</code>
        </section>
      </div>
    </div>
  );
}
