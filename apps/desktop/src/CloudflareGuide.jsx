import { useState } from "react";
import "./guide.css";

const img = (name, alt, cap) => (
  <figure className="gd-fig">
    <img src={`/guide/${name}.jpg`} alt={alt} loading="lazy" />
    <figcaption>{cap}</figcaption>
  </figure>
);

function Step({ n, title, children }) {
  return (
    <div className="gd-step">
      <div className="gd-num">{n}</div>
      <div className="gd-body">
        <h3>{title}</h3>
        {children}
      </div>
    </div>
  );
}

const Note = ({ kind = "tip", children }) => <div className={`gd-note gd-note-${kind}`}>{children}</div>;

/**
 * Panduan lengkap menyambungkan MCP jarak jauh lewat tunnel Cloudflare (mode Normal).
 * Screenshot diambil dari dashboard Cloudflare pada Desember 2026; tampilan Cloudflare bisa berubah.
 */
export default function CloudflareGuide({ port = 7821 }) {
  const target = `http://localhost:${port}`;
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(target);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      /* clipboard tidak tersedia: nilainya tetap tampil untuk disalin manual */
    }
  };

  return (
    <div className="gd">
      <header className="gd-hero">
        <h2>Sambungkan MCP jarak jauh lewat Cloudflare</h2>
        <p>
          Dengan tunnel, AI di luar komputermu bisa memakai Flow12 tanpa membuka port di router. Ikuti 14 langkah di
          bawah dari atas ke bawah.
        </p>
        <div className="gd-chips">
          <span>Butuh: akun Cloudflare dengan satu domain</span>
          <span>Waktu: sekitar 10 menit</span>
          <span>Screenshot: Desember 2026</span>
        </div>
      </header>

      <section className="gd-stage gd-cf">
        <div className="gd-stage-h">
          <h3>Buat tunnel</h3>
          <span className="gd-tag">Di Cloudflare</span>
        </div>
        <p className="gd-sub">Tunnel adalah jalur aman dari komputermu ke Cloudflare. Kamu cukup membuatnya sekali.</p>

        <Step n={1} title="Buka menu Tunnels">
          <p>
            Di dashboard Cloudflare pilih <b>Networking → Tunnels</b>, lalu klik <b>Create Tunnel</b>.
          </p>
          {img("tunnels", "Halaman Tunnels di Cloudflare", "Cloudflare · Des 2026")}
        </Step>
        <Step n={2} title="Beri nama tunnel">
          <p>
            Namanya bebas, misalnya <code>meaecosystem</code>. Nama ini hanya untuk membedakan tunnel di dashboard.
          </p>
          {img("nama", "Form nama tunnel", "Cloudflare · Des 2026")}
        </Step>
        <Step n={3} title="Pasang cloudflared sebagai service">
          <p>
            Pilih sistem operasimu. Jalankan perintah <b>Install as service</b>. Kalau Cloudflare menampilkan dua
            perintah, pilih yang ini.
          </p>
          <div className="gd-pair">
            {img("os", "Pilihan sistem operasi", "Pilih OS · Tunnel ID disamarkan")}
            {img("service", "Perintah Install as service", "Perintah di Linux · token disamarkan")}
          </div>
          <Note kind="warn">
            Token di perintah itu memberi akses ke tunnelmu. Jangan dibagikan atau dipotret tanpa disamarkan.
          </Note>
        </Step>
        <Step n={4} title="Tunggu sampai hijau">
          <p>
            Setelah muncul tulisan <b>Tunnel connected successfully</b>, klik <b>Continue</b>.
          </p>
          {img("sukses", "Tunnel terhubung", "Cloudflare · Des 2026")}
        </Step>
      </section>

      <section className="gd-stage gd-cf">
        <div className="gd-stage-h">
          <h3>Tambah route</h3>
          <span className="gd-tag">Di Cloudflare</span>
        </div>
        <p className="gd-sub">Route memberi tahu Cloudflare ke mana lalu lintas diarahkan: ke Flow12 di komputermu.</p>

        <Step n={5} title="Buka tunnel, lalu tab Routes">
          <p>
            Klik nama tunnel yang baru dibuat. Di sebelah <b>Overview</b> ada tab <b>Routes</b>.
          </p>
          <div className="gd-pair">
            {img("daftar", "Daftar tunnel", "Klik nama tunnel")}
            {img("routes", "Tab Routes kosong", "Tab Routes")}
          </div>
        </Step>
        <Step n={6} title="Add route, pilih Published application">
          <p>
            Klik <b>Add route</b>, lalu pilih <b>Published application</b>.
          </p>
          {img("jenis", "Pilihan jenis route", "Cloudflare · Des 2026")}
        </Step>
        <Step n={7} title="Pilih domain">
          <p>
            Pilih domainmu. Subdomain boleh diisi, misalnya <code>mcp</code>, sehingga alamatnya jadi{" "}
            <code>mcp.domainmu.com</code>. Catat alamat lengkap ini, kamu akan memakainya lagi di langkah 11.
          </p>
          {img("form", "Form published application", "Cloudflare · Des 2026")}
        </Step>
        <Step n={8} title="Isi Service URL dengan port Flow12">
          <p>
            Port lokal-mu saat ini <b>{port}</b>, jadi Service URL-nya:
          </p>
          <div className="gd-copy">
            <code>{target}</code>
            <button type="button" className="btn btn-small" onClick={copy}>
              {copied ? "Tersalin" : "Salin"}
            </button>
          </div>
          <div className="gd-pair">
            {img("port", "Port lokal di Flow12", "Flow12 · Port lokal")}
            {img("svcurl", "Service URL terisi", "Cloudflare · Service URL")}
          </div>
          <Note>
            Port di Service URL harus sama persis dengan Port lokal di Flow12. Setelah itu klik <b>Add route</b>. Kalau
            kamu mengganti Port lokal nanti, ubah juga route-nya di Cloudflare.
          </Note>
        </Step>
      </section>

      <section className="gd-stage gd-cf">
        <div className="gd-stage-h">
          <h3>Ambil token</h3>
          <span className="gd-tag">Di Cloudflare</span>
        </div>
        <Step n={9} title="Salin Tunnel token">
          <p>
            Kembali ke tab <b>Overview</b> pada tunnel yang sama, cari kotak <b>Tunnel token</b>, lalu salin. Token
            biasanya diawali <code>eyJ</code>.
          </p>
          {img("token", "Kotak Tunnel token", "Cloudflare · Des 2026")}
          <Note kind="warn">Siapa pun yang memegang token ini bisa menjalankan tunnelmu. Simpan baik-baik.</Note>
        </Step>
      </section>

      <section className="gd-stage gd-fl">
        <div className="gd-stage-h">
          <h3>Isi di Flow12</h3>
          <span className="gd-tag">Di Flow12</span>
        </div>
        <Step n={10} title="Simpan token">
          <p>
            Di <b>Koneksi &amp; tunnel</b>, tempel token ke kolom <b>Token tunnel Cloudflare</b>, lalu klik{" "}
            <b>Simpan token</b>.
          </p>
          {img("flowtoken", "Kolom token tunnel di Flow12", "Flow12 · Koneksi & tunnel")}
        </Step>
        <Step n={11} title="Isi Host publik">
          <p>
            Tulis alamat yang kamu daftarkan di langkah 7, misalnya <code>mcp.domainmu.com</code>.
          </p>
        </Step>
        <Step n={12} title="Nyalakan tunnel">
          <p>
            Klik <b>Nyalakan tunnel</b>. Status akan berubah dari "Tunnel mati" menjadi aktif.
          </p>
        </Step>
      </section>

      <section className="gd-stage gd-fl">
        <div className="gd-stage-h">
          <h3>Sambung ke AI</h3>
          <span className="gd-tag">Langkah terakhir</span>
        </div>
        <Step n={13} title="Buka bagian URL & token">
          <p>
            Kembali ke menu <b>MCP jarak jauh</b>, lalu buka <b>URL &amp; token</b>.
          </p>
        </Step>
        <Step n={14} title="Salin ke konektor MCP kustom">
          <p>
            Salin <b>URL konektor</b> dan <b>Token / Kunci API</b>, lalu tempel ke konektor MCP kustom di AI yang kamu
            pakai. Di claude.ai: Plugin → Tambahkan → Konektor kustom, pilih metode masuk <b>Kunci API</b>.
          </p>
        </Step>
        <div className="gd-done">
          <strong>Selesai</strong>
          <p>
            Kalau AI-mu sudah bisa memanggil Flow12, tunnel berjalan. Kalau gagal, cek dulu apakah status tunnel aktif dan
            port-nya sama di kedua sisi.
          </p>
        </div>
      </section>
    </div>
  );
}
