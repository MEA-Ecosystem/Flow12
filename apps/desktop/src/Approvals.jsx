import { useEffect, useState } from "react";
import { api } from "./api";

/** Kartu persetujuan untuk node "Tunggu persetujuan", tampil di halaman mana pun. */
export default function Approvals() {
  const [list, setList] = useState([]);

  useEffect(() => {
    const load = () => api.approvals_list().then((next) => setList(next ?? [])).catch(() => {});
    load();
    const timer = setInterval(load, 2000);
    return () => clearInterval(timer);
  }, []);

  const decide = (id, approve) => {
    setList((all) => all.filter((p) => p.id !== id));
    api.approval_decide({ id, approve }).catch(() => {});
  };

  if (!list.length) return null;
  return (
    <div style={{ position: "fixed", right: 16, bottom: 16, zIndex: 1000, width: 320, display: "grid", gap: 8 }} role="alertdialog" aria-label="Persetujuan">
      {list.map((p) => (
        <div key={p.id} style={{ background: "var(--c-surface-raised)", border: "1px solid var(--c-accent)", borderRadius: 12, padding: 14 }}>
          <strong>Menunggu persetujuan</strong>
          <p style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere", maxHeight: 200, overflow: "auto" }}>{p.message}</p>
          <button className="btn btn-small btn-primary" onClick={() => decide(p.id, true)}>Setujui</button>{" "}
          <button className="btn btn-small btn-danger" onClick={() => decide(p.id, false)}>Tolak</button>
        </div>
      ))}
    </div>
  );
}
