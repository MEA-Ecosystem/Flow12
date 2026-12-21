// Hubungan induk-anak antar workflow. Tidak ada data baru di disk: "folder" ini
// diturunkan dari node SubWorkflow, yang hanya menyimpan ID workflow anak.
// Satu anak boleh dipakai banyak induk, jadi bisa muncul di beberapa tempat.

/** ID workflow anak yang dipanggil `wf`, tanpa duplikat. */
export function childIds(wf) {
  const ids = new Set();
  for (const node of Object.values(wf.nodes)) {
    if (node.kind.type === "SubWorkflow" && node.kind.workflow_id) ids.add(node.kind.workflow_id);
  }
  return [...ids];
}

/** Peta ID anak -> daftar workflow induknya. */
export function parentsMap(list) {
  const map = new Map();
  for (const wf of list) {
    for (const id of childIds(wf)) {
      if (!map.has(id)) map.set(id, []);
      map.get(id).push(wf);
    }
  }
  return map;
}

const byName = (a, b) => a.name.localeCompare(b.name, "id");

/**
 * Pohon untuk daftar workflow: akar = workflow yang tidak dipakai workflow
 * lain, dengan anaknya bersarang di bawah. Mengembalikan [{ wf, key, children }].
 * `key` unik per posisi (jalur dari akar), karena satu anak bisa muncul di
 * beberapa induk. Anak yang sudah tidak ada dilewati.
 */
export function buildTree(list) {
  const byId = new Map(list.map((wf) => [wf.id, wf]));
  const used = new Set();
  for (const wf of list) for (const id of childIds(wf)) if (byId.has(id) && id !== wf.id) used.add(id);

  const grow = (wf, parentKey, trail) => {
    const key = parentKey ? `${parentKey}/${wf.id}` : wf.id;
    const nextTrail = new Set(trail).add(wf.id);
    const children = childIds(wf)
      .map((id) => byId.get(id))
      // `trail` hanya jaring pengaman: daemon sudah menolak putaran saat menyimpan.
      .filter((child) => child && !nextTrail.has(child.id))
      .sort(byName)
      .map((child) => grow(child, key, nextTrail));
    return { wf, key, children };
  };

  // Semua workflow dalam satu putaran (mustahil, tapi file bisa diubah manual) tetap tampil.
  const roots = list.filter((wf) => !used.has(wf.id));
  return (roots.length || !list.length ? roots : list).map((wf) => grow(wf, "", new Set()));
}

/** Meratakan pohon jadi baris untuk daftar; cabang di `collapsed` (kumpulan key) tidak dibuka. */
export function flattenTree(tree, collapsed = new Set(), depth = 0) {
  const rows = [];
  for (const node of tree) {
    const hasChildren = node.children.length > 0;
    const open = hasChildren && !collapsed.has(node.key);
    rows.push({ wf: node.wf, key: node.key, depth, hasChildren, open });
    if (open) rows.push(...flattenTree(node.children, collapsed, depth + 1));
  }
  return rows;
}

/** Semua leluhur `id` (induk, induk dari induk, ...), sebagai kumpulan ID. */
export function ancestorsOf(list, id) {
  const parents = parentsMap(list);
  const seen = new Set();
  const stack = [id];
  while (stack.length) {
    const at = stack.pop();
    for (const parent of parents.get(at) || []) {
      if (!seen.has(parent.id)) {
        seen.add(parent.id);
        stack.push(parent.id);
      }
    }
  }
  return seen;
}

/**
 * Workflow yang boleh dipilih sebagai anak oleh `currentId`: bukan dirinya
 * sendiri dan bukan leluhurnya (kalau tidak, terbentuk putaran).
 */
export function candidateChildren(list, currentId) {
  const banned = ancestorsOf(list, currentId);
  banned.add(currentId);
  return list.filter((wf) => !banned.has(wf.id)).sort(byName);
}
