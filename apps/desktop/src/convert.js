// Konversi antara workflow di disk dan node/edge React Flow.
// Teks bebas (argumen, header) disimpan mentah di formulir dan baru di-parse saat menyimpan.

import { KINDS } from "./kinds";

const orNull = (text) => (text && text.trim() !== "" ? text : null);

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
    case "TriggerFileWatch":
    case "ListFiles":
      return { type, path: rest.path, pattern: rest.pattern ?? "" };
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
    case "HttpRequest": {
      const headers = {};
      for (const line of form.headersText.split("\n")) {
        const at = line.indexOf(":");
        if (at > 0) headers[line.slice(0, at).trim()] = line.slice(at + 1).trim();
      }
      return { type, url: form.url, method: form.method, headers, body: orNull(form.body) };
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
    if (node.kind.type === "Condition") {
      link(node.kind.on_true, "true");
      link(node.kind.on_false, "false");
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
      next: node.data.form.type === "Condition" ? null : (links.out ?? null),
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
