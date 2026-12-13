// Backend tiruan untuk menjalankan UI di browser biasa.

const now = () => new Date().toISOString();
const db = new Map();
const runs = new Map();
let up = true;
let autostart = false;

function blank(name) {
  const id = crypto.randomUUID();
  const entry = crypto.randomUUID();
  return {
    id,
    name,
    enabled: true,
    nodes: {
      [entry]: {
        id: entry,
        label: "Manual",
        kind: { type: "TriggerManual" },
        next: null,
        position: { x: 40, y: 120 },
      },
    },
    entry_node: entry,
    created_at: now(),
    updated_at: now(),
  };
}

export default async function call(name, args) {
  switch (name) {
    case "list_workflows":
      return [...db.values()];
    case "new_workflow": {
      const wf = blank(args.name);
      db.set(wf.id, wf);
      return wf;
    }
    case "save_workflow": {
      const wf = { ...args.workflow, updated_at: now() };
      db.set(wf.id, wf);
      return wf;
    }
    case "delete_workflow":
      db.delete(args.id);
      return null;
    case "check_cron": {
      if (args.expr.trim().split(/\s+/).length !== 5) throw "ekspresi cron tidak valid";
      return [1, 2, 3].map((h) => new Date(Date.now() + h * 3600e3).toISOString());
    }
    case "history":
      return runs.get(args.id) || [];
    case "get_alerts":
      return { mode: "notify", alarm_minutes: 5, command: "" };
    case "get_show_tray":
      return true;
    case "set_show_tray":
      return null;
    case "get_close_to_tray":
      return false;
    case "set_close_to_tray":
    case "set_alerts":
    case "test_alert":
    case "silence_alarm":
      return null;
    case "alarm_ringing":
      return false;
    case "autostart_enabled":
      return autostart;
    case "set_autostart":
      autostart = args.enabled;
      return null;
    case "mcp_config":
      return JSON.stringify({ mcpServers: { flow12: { command: "flow12-desktop", args: ["--mcp"] } } }, null, 2);
    case "daemon_running":
      return up;
    case "start_daemon":
      up = true;
      return null;
    case "stop_daemon":
      up = false;
      return null;
    case "run_workflow": {
      const wf = db.get(args.id);
      const steps = [];
      let id = wf.entry_node;
      while (id) {
        const node = wf.nodes[id];
        steps.push({
          node_id: id,
          label: node.label,
          status: "success",
          output: "(contoh output)",
          finished_at: now(),
        });
        id = node.next;
      }
      const execution = {
        id: crypto.randomUUID(),
        workflow_id: wf.id,
        status: "success",
        started_at: now(),
        steps,
      };
      runs.set(wf.id, [execution, ...(runs.get(wf.id) || [])]);
      return execution;
    }
    default:
      throw new Error(`perintah tidak dikenal: ${name}`);
  }
}
