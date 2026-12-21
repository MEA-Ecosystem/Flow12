import { createContext } from "react";

// Daftar semua workflow dan cara membuka salah satunya, untuk node "Jalankan
// workflow" (menampilkan nama anak yang terkini dan tombol Buka workflow asli).
export const WorkflowsContext = createContext({ list: [], currentId: null, open: () => {} });
