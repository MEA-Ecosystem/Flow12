// Konversi antara workflow di disk dan node/edge React Flow.
// Teks bebas (argumen, header) disimpan mentah di formulir dan baru di-parse saat menyimpan.

import { KINDS, caseValues, clampConcurrency, parallelCount } from "./kinds";

const orNull = (text) => (text && text.trim() !== "" ? text : null);

function parseHeaders(text) {
  const headers = {};
  for (const line of (text || "").split("\n")) {
    const at = line.indexOf(":");
    if (at > 0) headers[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
  return headers;
}

function toForm(kind) {
  const { type, ...rest } = kind;
  switch (type) {
    case "RunShellCommand":
      return {
        type,
        command: rest.command,
        argsText: (rest.args || []).join("\n"),
        working_dir: rest.working_dir ?? "",
      };
    case "HttpRequest":
      return {
        type,
        url: rest.url,
        method: rest.method,
        headersText: Object.entries(rest.headers || {})
          .map(([name, value]) => `${name}: ${value}`)
          .join("\n"),
        body: rest.body ?? "",
      };
    case "DownloadFile": {
      const { headers, ...other } = rest;
      return { type, ...other, headersText: Object.entries(headers || {}).map(([n, v]) => `${n}: ${v}`).join("\n") };
    }
    case "TriggerFileWatch":
    case "ListFiles":
      return { type, path: rest.path, pattern: rest.pattern ?? "" };
    case "Switch":
      return { type, expression: rest.expression, casesText: (rest.cases || []).map((c) => c.value).join("\n") };
    case "ForEach":
      return { type, concurrency: rest.concurrency ?? 1 };
    case "While":
      return { type, condition: rest.condition ?? "", max_iterations: rest.max_iterations ?? 100, interval_secs: rest.interval_secs ?? 0 };
    case "Regex":
      return { type, mode: rest.mode ?? "find", pattern: rest.pattern ?? "", replacement: rest.replacement ?? "", group: rest.group ?? 0, input: rest.input ?? "" };
    case "Parallel":
      return { type, count: Math.max(2, (rest.branches || []).length) };
    default:
      return { type, ...rest };
  }
}

function fromForm(form, links) {
  const { type } = form;
  switch (type) {
    case "RunShellCommand": {
      const args = form.argsText.split("\n");
      while (args.length && args[args.length - 1] === "") args.pop();
      return { type, command: form.command, args, working_dir: orNull(form.working_dir) };
    }
    case "HttpRequest":
      return { type, url: form.url, method: form.method, headers: parseHeaders(form.headersText), body: orNull(form.body) };
    case "DownloadFile":
      return {
        type,
        url: form.url,
        path: form.path,
        headers: parseHeaders(form.headersText),
        overwrite: Boolean(form.overwrite),
        max_mb: Math.min(2048, Math.max(1, Math.trunc(Number(form.max_mb)) || 200)),
      };
    case "Email": {
      const { headersText, ...email } = form;
      return { ...email, port: Math.min(65535, Math.max(1, Math.trunc(Number(form.port)) || 587)) };
    }
    case "TriggerFileWatch":
    case "ListFiles":
      return { type, path: form.path, pattern: orNull(form.pattern) };
    case "Condition":
      return {
        type,
        expression: form.expression,
        on_true: links.true ?? null,
        on_false: links.false ?? null,
      };
    case "Switch":
      return {
        type,
        expression: form.expression,
        cases: caseValues(form.casesText).map((value, i) => ({ value, next: links[`c${i}`] ?? null })),
        default: links.default ?? null,
      };
    case "ForEach":
      return { type, body: links.body ?? null, concurrency: clampConcurrency(form.concurrency) };
    case "TryCatch":
      return { type, body: links.body ?? null, on_error: links.on_error ?? null };
    case "TriggerSystemEvent":
      return {
        type,
        event: form.event,
        threshold: Math.min(99, Math.max(1, Math.trunc(Number(form.threshold)) || 20)),
      };
    case "While":
      return {
        type,
        condition: form.condition,
        body: links.body ?? null,
        max_iterations: Math.min(1000, Math.max(1, Math.trunc(Number(form.max_iterations)) || 100)),
        interval_secs: Math.min(3600, Math.max(0, Math.trunc(Number(form.interval_secs)) || 0)),
      };
    case "Regex":
      return {
        type,
        mode: form.mode,
        pattern: form.pattern,
        replacement: form.replacement ?? "",
        group: Math.min(255, Math.max(0, Math.trunc(Number(form.group)) || 0)),
        input: form.input ? form.input : null,
      };
    case "Parallel":
      return {
        type,
        branches: Array.from({ length: parallelCount(form) }, (_, i) => links[`b${i}`]).filter(Boolean),
      };
    case "Delay":
      return { type, seconds: Math.min(3600, Math.max(0, Math.floor(Number(form.seconds)) || 0)) };
    default:
      return { ...form };
  }
}

export function toFlow(workflow) {
  const nodes = [];
  const edges = [];
  for (const node of Object.values(workflow.nodes)) {
    nodes.push({
      id: node.id,
      type: "step",
      position: node.position,
      deletable: node.id !== workflow.entry_node,
      data: {
        label: node.label,
        form: toForm(node.kind),
        run: { retries: node.retries ?? 0, timeout_secs: node.timeout_secs },
        isEntry: node.id === workflow.entry_node,
      },
    });
    const link = (target, handle) =>
      target &&
      edges.push({
        id: `${node.id}:${handle}`,
        source: node.id,
        sourceHandle: handle,
        target,
      });
    link(node.next, "out");
    const k = node.kind;
    if (k.type === "Condition") {
      link(k.on_true, "true");
      link(k.on_false, "false");
    } else if (k.type === "Switch") {
      (k.cases || []).forEach((c, i) => link(c.next, `c${i}`));
      link(k.default, "default");
    } else if (k.type === "ForEach") {
      link(k.body, "body");
    } else if (k.type === "While") {
      link(k.body, "body");
    } else if (k.type === "TryCatch") {
      link(k.body, "body");
      link(k.on_error, "on_error");
    } else if (k.type === "Parallel") {
      (k.branches || []).forEach((target, i) => link(target, `b${i}`));
    }
  }
  return { nodes, edges };
}

export function toWorkflow(base, nodes, edges) {
  const out = {};
  for (const node of nodes) {
    const links = {};
    for (const edge of edges) {
      if (edge.source === node.id) links[edge.sourceHandle] = edge.target;
    }
    out[node.id] = {
      id: node.id,
      label: node.data.label,
      kind: fromForm(node.data.form, links),
      // Condition dan Switch memilih jalur lewat isi kind-nya, bukan `next`.
      next: ["Condition", "Switch"].includes(node.data.form.type) ? null : (links.out ?? null),
      ...node.data.run,
      position: { x: Math.round(node.position.x), y: Math.round(node.position.y) },
    };
  }
  return { ...base, nodes: out };
}

export function newNode(type, position) {
  return {
    id: crypto.randomUUID(),
    type: "step",
    position,
    data: { label: KINDS[type].title, form: { type, ...KINDS[type].blank() }, isEntry: false },
  };
}

/** Apakah menyambung `source` ke `target` membuat alur berputar? */
export function wouldCycle(edges, source, target) {
  const seen = new Set();
  const stack = [target];
  while (stack.length) {
    const id = stack.pop();
    if (id === source) return true;
    if (seen.has(id)) continue;
    seen.add(id);
    for (const edge of edges) if (edge.source === id) stack.push(edge.target);
  }
  return false;
}

/**
 * Mencari node yang dipakai bersama oleh dua jalur yang berjalan sendiri-sendiri
 * (isi ForEach, jalur Parallel, atau jalur lanjutannya). Daemon menolak yang
 * seperti ini saat menyimpan; fungsi ini membuatnya tertolak sejak disambung.
 * Mengembalikan { owner, node } atau null.
 */
export function findSharedBranch(nodes, edges) {
  const out = new Map();
  for (const edge of edges) {
    if (!out.has(edge.source)) out.set(edge.source, []);
    out.get(edge.source).push(edge);
  }
  const reach = (start) => {
    const seen = new Set();
    const stack = [start];
    while (stack.length) {
      const id = stack.pop();
      if (seen.has(id)) continue;
      seen.add(id);
      for (const edge of out.get(id) || []) stack.push(edge.target);
    }
    return seen;
  };
  for (const node of nodes) {
    const type = node.data.form.type;
    if (type !== "ForEach" && type !== "Parallel" && type !== "TryCatch" && type !== "While") continue;
    const own = out.get(node.id) || [];
    const claimed = new Set();
    for (const edge of own.filter((e) => e.sourceHandle === "out")) {
      for (const id of reach(edge.target)) claimed.add(id);
    }
    for (const edge of own.filter((e) => e.sourceHandle !== "out")) {
      for (const id of reach(edge.target)) {
        if (claimed.has(id)) return { owner: node.id, node: id };
        claimed.add(id);
      }
    }
  }
  return null;
}
