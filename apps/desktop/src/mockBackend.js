// Backend tiruan untuk menjalankan UI di browser biasa.

const now = () => new Date().toISOString();
const db = new Map();
const runs = new Map();
const variables = new Map(); // name -> { name, is_secret, value? } — tiruan variables.json + keychain
let up = true;
let autostart = false;
// Tiruan cloudflared: belum terpasang sampai "diunduh".
const cf = { installed: false };
const cfStatus = () => ({
  supported: true,
  installed: cf.installed,
  managed: cf.installed,
  path: cf.installed ? "/home/kudo/.local/share/flow12/bin/cloudflared" : null,
  version: cf.installed ? "2026.12.1" : null,
  install_dir: "/home/kudo/.local/share/flow12/bin",
});
// Tiruan remote-access.json. Token baru "terlihat" lewat remote_token, seperti aslinya.
const remote = { enabled: false, port: 7821, public_host: null, token: null, workflows: new Set(), tunnel: false, mode: "try", provider: "cloudflare", named: false, tunnelToken: null };
// Tiruan tunnel yang dijalankan daemon: menyambung sebentar, lalu "hidup" dengan alamat acak.
const ts = { installed: false, loggedIn: false, checks: 0, operator: false };
const tun = { phase: "stopped", host: null, own: false };
let tunTimer;
const stopMockTunnel = () => {
  clearTimeout(tunTimer);
  if (tun.own && tun.host && remote.public_host === tun.host) remote.public_host = null;
  Object.assign(tun, { phase: "stopped", host: null, own: false, message: null });
};
const startMockTunnel = () => {
  stopMockTunnel();
  tun.phase = "starting";
  tunTimer = setTimeout(() => {
    tun.phase = "running";
    tun.host = `mock-${Math.random().toString(36).slice(2, 8)}-fox.trycloudflare.com`;
    tun.own = true;
    remote.public_host = tun.host;
  }, 1800);
};
// Tunnel bernama: alamat milik user, tidak pernah diubah atau dihapus tunnelnya.
const startMockNamed = () => {
  stopMockTunnel();
  if (remote.provider === "tailscale") {
    if (!ts.installed || !ts.loggedIn) {
      Object.assign(tun, { phase: "failed", message: !ts.installed ? "Tailscale belum terpasang, pasang dulu dari Pengaturan" : "Tailscale belum login; klik Masuk ke Tailscale di Pengaturan" });
      return;
    }
    tun.phase = "starting";
    tunTimer = setTimeout(() => {
      tun.phase = "running";
      tun.host = "laptop-kudo.tail1234.ts.net";
      tun.own = true;
      remote.public_host = tun.host;
    }, 1500);
    return;
  }
  if (!remote.tunnelToken || !remote.public_host) {
    Object.assign(tun, { phase: "failed", message: "isi token tunnel dan host publik dulu, baru tunnel bisa dinyalakan" });
    return;
  }
  tun.phase = "starting";
  tunTimer = setTimeout(() => {
    tun.phase = "running";
    tun.host = remote.public_host;
  }, 1500);
};
const fakeToken = () => "f12_" + (crypto.randomUUID() + crypto.randomUUID()).replaceAll("-", "");
const remoteView = () => ({
  enabled: remote.enabled,
  port: remote.port,
  public_host: remote.public_host,
  connector_url: remote.public_host ? `https://${remote.public_host}/mcp` : null,
  has_token: remote.token !== null,
  workflows: [...remote.workflows],
  tunnel: remote.tunnel,
  mode: remote.mode,
  provider: remote.provider,
  named_tunnel: remote.named,
  has_tunnel_token: remote.tunnelToken !== null,
  listening: remote.enabled && up,
  tunnel_state: { phase: tun.phase, ...(tun.host ? { host: tun.host } : {}), ...(tun.message ? { message: tun.message } : {}) },
});
// Mock login: tidak ada browser/deep link sungguhan di sini -- "login"
// langsung sukses supaya tampilan tombol Akun bisa dicoba di browser
// biasa. `profile` sengaja diisi BELAKANGAN (lihat open_login) untuk
// mensimulasikan fetch_profile() daemon yang terpisah dari exchange
// token -- supaya fallback inisial di UI juga bisa dicoba.
let loggedIn = false;
let profile = null;

// Tiruan log real-time daemon: eksekusi menerbitkan peristiwa bernomor urut,
// dibaca lewat live_events({ since }) seperti polling asli.
const liveEpoch = Date.now();
const liveBus = [];
let liveSeq = 0;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function emit(wf, runId, kind, extra = {}) {
  liveBus.push({ seq: ++liveSeq, at: now(), workflow_id: wf.id, workflow_name: wf.name, run_id: runId, kind, ...extra });
  if (liveBus.length > 500) liveBus.shift();
}

// Terminal tiruan: shell mini yang hanya menggaungkan ketikan, supaya panel
// terminal bisa dicoba di browser tanpa daemon. `exit` mengakhiri sesi.
let termAi = { local: false, remote: false, restrict_dirs: false, dirs: [] };
const terms = new Map(); // id -> { info, chunks: [{ seq, text }], seq, exit }
const toB64 = (text) => btoa(unescape(encodeURIComponent(text)));
function termPrint(t, text) {
  t.seq += 1;
  t.chunks.push({ seq: t.seq, text });
}
function termInput(t, data) {
  for (const ch of data) {
    if (t.exit !== null) return;
    if (ch === "\r") {
      const line = t.line.trim();
      t.line = "";
      termPrint(t, "\r\n");
      if (line === "exit") {
        t.exit = 0;
        return;
      }
      if (line) termPrint(t, `(mode browser) ${line}: perintah nyata hanya jalan di aplikasi desktop\r\n`);
      termPrint(t, "$ ");
    } else if (ch === "\x7f") {
      if (t.line) {
        t.line = t.line.slice(0, -1);
        termPrint(t, "\b \b");
      }
    } else if (ch === "\x03") {
      t.line = "";
      termPrint(t, "^C\r\n$ ");
    } else if (ch >= " ") {
      t.line += ch;
      termPrint(t, ch);
    }
  }
}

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

let mockDebug;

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
    case "delete_workflow": {
      const users = [...db.values()].filter((w) => w.id !== args.id && Object.values(w.nodes).some((n) => n.kind.type === "SubWorkflow" && n.kind.workflow_id === args.id));
      if (users.length) throw `workflow ini masih dipakai oleh: ${users.map((w) => w.name).join(", ")}. Lepas dulu node-nya di sana, baru hapus.`;
      db.delete(args.id);
      return null;
    }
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
    case "list_variables":
      return [...variables.values()].sort((a, b) => a.name.localeCompare(b.name));
    case "set_variable": {
      if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(args.name)) throw `nama variable '${args.name}' tidak valid`;
      variables.set(args.name, {
        name: args.name,
        is_secret: args.isSecret,
        // Tiruan OS keychain: sama seperti backend asli, nilai secret
        // tidak pernah dikirim balik ke UI lewat list_variables.
        value: args.isSecret ? undefined : args.value,
      });
      return null;
    }
    case "delete_variable":
      if (!variables.has(args.name)) throw `variable '${args.name}' tidak ditemukan`;
      variables.delete(args.name);
      return null;
    case "open_login":
      // Tidak ada browser sungguhan di mock -- anggap langsung berhasil
      // setelah jeda singkat, meniru alur browser eksternal + deep link.
      setTimeout(() => {
        loggedIn = true;
        // Profil nyusul agak lambat (meniru fetch_profile() daemon yang
        // terpisah) -- UI harus sempat menampilkan fallback inisial.
        setTimeout(() => {
          profile = {
            display_name: "Kudo (demo)",
            username: "kudo",
            email: "demo@meaecosystem.com",
            avatar_url: null, // null -> UI tetap pakai inisial "K"
          };
        }, 1500);
      }, 800);
      return null;
    case "auth_status":
      return { logged_in: loggedIn, profile };
    case "auth_logout":
      loggedIn = false;
      profile = null;
      return null;
    case "mcp_config":
      return JSON.stringify({ mcpServers: { flow12: { command: "flow12-desktop", args: ["--mcp"] } } }, null, 2);
    case "tailscale_status":
      await sleep(300);
      // Pengembangan di browser: anggap Tailscale terpasang setelah dicek ketiga kalinya.
      if (++ts.checks >= 3) ts.installed = true;
      return {
        os: "linux",
        installed: ts.installed,
        path: ts.installed ? "/usr/bin/tailscale" : null,
        state: !ts.installed ? "not_installed" : ts.loggedIn ? "running" : "needs_login",
        host: ts.loggedIn ? "laptop-kudo.tail1234.ts.net" : null,
        auth_url: null,
        problem: null,
        download_url: "https://tailscale.com/download",
        operator_ok: ts.operator,
        user: "kudo",
      };
    case "tailscale_grant_operator":
      await sleep(700);
      ts.operator = true;
      return null;
    case "tailscale_login":
      await sleep(500);
      ts.loggedIn = true;
      return { done: false, url: "https://login.tailscale.com/a/mock123" };
    case "open_app_password_page":
      return null;
    case "open_tailscale_url":
      if (!/^https:\/\/([a-z0-9-]+\.)*tailscale\.com(\/|$)/.test(args.url)) throw "hanya tautan tailscale.com yang bisa dibuka dari sini";
      globalThis.open?.(args.url, "_blank");
      return null;
    case "cloudflared_status":
      return cfStatus();
    case "cloudflared_plan":
      await sleep(600);
      return {
        version: "2026.12.1",
        asset: "cloudflared-linux-amd64",
        url: "https://github.com/cloudflare/cloudflared/releases/download/2026.12.1/cloudflared-linux-amd64",
        size: 40695836,
        sha256: "0b11d07d65a43a66da5f9a883a8defe8aa5da0d69b4cfcf461601cd32cbf7657",
        dest: "/home/kudo/.local/share/flow12/bin/cloudflared",
        source: "github.com/cloudflare/cloudflared",
      };
    case "cloudflared_install":
      await sleep(1500);
      cf.installed = true;
      return cfStatus();
    case "cloudflared_remove":
      cf.installed = false;
      return cfStatus();
    case "remote_status":
      return remoteView();
    case "remote_set_enabled":
      if (args.enabled) remote.token ??= fakeToken();
      remote.enabled = args.enabled;
      if (!args.enabled) stopMockTunnel();
      else if (remote.mode === "try" && remote.tunnel) startMockTunnel();
      else if (remote.mode === "normal" && remote.named) startMockNamed();
      return remoteView();
    case "remote_set_port":
      if (!(args.port >= 1024 && args.port <= 65535)) throw "port harus antara 1024 dan 65535";
      remote.port = args.port;
      return remoteView();
    case "remote_set_host": {
      const host = args.host.trim().toLowerCase().replace(/^https:\/\//, "").split("/")[0];
      if (host && !/^[a-z0-9]([a-z0-9.-]*[a-z0-9])?(:\d{1,5})?$/.test(host)) throw "nama host tidak valid";
      remote.public_host = host || null;
      return remoteView();
    }
    case "remote_set_workflow":
      remote.workflows[args.allowed ? "add" : "delete"](args.id);
      return remoteView();
    case "remote_set_tunnel":
      remote.tunnel = args.enabled;
      if (args.enabled) startMockTunnel();
      else stopMockTunnel();
      return remoteView();
    case "remote_restart_tunnel":
      if (remote.tunnel) startMockTunnel();
      return remoteView();
    case "remote_set_mode":
      remote.mode = args.mode;
      stopMockTunnel();
      if (args.mode === "normal" && remote.named && remote.enabled) startMockNamed();
      else if (args.mode === "try" && remote.tunnel && remote.enabled) startMockTunnel();
      return remoteView();
    case "remote_set_provider":
      remote.provider = args.provider;
      if (remote.mode === "normal") stopMockTunnel();
      return remoteView();
    case "remote_set_tunnel_token": {
      const text = (args.token ?? "").trim();
      if (!text) remote.tunnelToken = null;
      else {
        const token = text.split(/\s+/).pop().replace(/^["']|["']$/g, "");
        if (!/^[A-Za-z0-9+/=_.-]{20,4096}$/.test(token)) {
          throw "token tunnel tidak valid; salin token lengkap dari dashboard Cloudflare";
        }
        remote.tunnelToken = token;
      }
      return remoteView();
    }
    case "remote_set_named_tunnel":
      remote.named = args.enabled;
      if (args.enabled && remote.enabled && remote.mode === "normal") startMockNamed();
      else stopMockTunnel();
      return remoteView();
    case "remote_token":
      return remote.token;
    case "remote_new_token":
      remote.token = fakeToken();
      return remote.token;
    case "daemon_running":
      return up;
    case "start_daemon":
      up = true;
      return null;
    case "stop_daemon":
      up = false;
      return null;
    case "approvals_list":
      return [];
    case "approval_decide":
      return null;
    case "browser_state":
      return { installed: true, profiles: [{ name: "kerja", local: true, remote: false, paused: false, open: false, activity: "" }] };
    case "browser_plan":
      return { name: "Google Chrome", url: "", bytes: null, needsAdmin: true };
    case "browser_view":
      return null;
    case "browser_install":
    case "browser_profile":
    case "browser_input":
      return null;
    case "mcp_servers_list":
      return [];
    case "mcp_servers_import":
    case "mcp_server_test":
      return [];
    case "mcp_server_login":
    case "mcp_server_update":
    case "mcp_server_remove":
      return null;
    case "screen_ai_get":
      return { local: false, remote: false };
    case "screen_ai_set":
      return args.settings;
    case "term_ai_get":
      return termAi;
    case "term_ai_set":
      termAi = { ...args.settings };
      return termAi;
    case "term_create": {
      const id = crypto.randomUUID().slice(0, 8);
      const info = { id, title: "mock-sh", shell: "/bin/mock-sh", cwd: "/home/kudo", origin: "user", created: now(), running: true, exit_code: null };
      const t = { info, chunks: [], seq: 0, exit: null, line: "" };
      terms.set(id, t);
      termPrint(t, "Terminal tiruan (mode browser). Ketik apa saja, `exit` untuk keluar.\r\n$ ");
      return info;
    }
    case "term_list":
      return [...terms.values()].map((t) => ({ ...t.info, running: t.exit === null, exit_code: t.exit }));
    case "term_write": {
      const t = terms.get(args.id);
      if (!t) throw "sesi terminal tidak ditemukan";
      termInput(t, args.data);
      return null;
    }
    case "term_resize":
      if (!terms.has(args.id)) throw "sesi terminal tidak ditemukan";
      return null;
    case "term_kill":
      if (!terms.delete(args.id)) throw "sesi terminal tidak ditemukan";
      return null;
    case "term_read": {
      const t = terms.get(args.id);
      if (!t) throw "sesi terminal tidak ditemukan";
      const deadline = Date.now() + Math.min(args.waitMs ?? 0, 1000);
      while (t.seq <= args.since && t.exit === null && Date.now() < deadline) await sleep(30);
      const fresh = t.chunks.filter((c) => c.seq > args.since);
      const next = fresh.length ? fresh[fresh.length - 1].seq : Math.min(args.since, t.seq);
      return { next, data: toB64(fresh.map((c) => c.text).join("")), truncated: false, exited: next === t.seq ? t.exit : null };
    }
    case "live_events": {
      const since = args.since > liveSeq ? 0 : args.since;
      return { epoch: liveEpoch, next: liveSeq, events: liveBus.filter((e) => e.seq > since) };
    }
    case "debug_start":
    case "debug_next": {
      if (args.workflow) mockDebug = { nodes: Object.values(args.workflow.nodes), at: 0 };
      else mockDebug.at = args.resume ? mockDebug.nodes.length : mockDebug.at + 1;
      const n = mockDebug.nodes[mockDebug.at];
      const steps = mockDebug.nodes.slice(0, mockDebug.at).map((x) => ({ node_id: x.id, label: x.label, status: "success", output: "contoh", plan: null }));
      return { paused: Boolean(n), node_id: n?.id ?? null, label: n?.label ?? null, input: "contoh", status: "success", steps };
    }
    case "debug_stop":
      return null;
    case "resume_plan":
      return { node_id: "n", label: "node gagal", input: "" };
    case "resume_workflow":
      return { status: "success", steps: [] };
    case "shadow_mode":
      return null;
    case "shadow_run": {
      const all = Object.values(args.workflow.nodes).filter((n) => !args.nodes.length || args.nodes.includes(n.id));
      return { status: "success", steps: all.map((n) => ({ node_id: n.id, label: n.label, status: "success", output: "", plan: `simulasi ${n.kind.type}` })) };
    }
    case "run_workflow": {
      const wf = db.get(args.id);
      const steps = [];
      const execution = {
        id: crypto.randomUUID(),
        workflow_id: wf.id,
        status: "success",
        started_at: now(),
        steps,
      };
      emit(wf, execution.id, "run_started");
      let id = wf.entry_node;
      while (id) {
        const node = wf.nodes[id];
        emit(wf, execution.id, "step_started", { node_id: id, label: node.label });
        await sleep(600); // supaya kemajuan sempat terlihat
        const output = "(contoh output)";
        steps.push({ node_id: id, label: node.label, status: "success", output, finished_at: now() });
        emit(wf, execution.id, "step_finished", { node_id: id, label: node.label, status: "success", output });
        id = node.next;
      }
      emit(wf, execution.id, "run_finished", { status: "success" });
      runs.set(wf.id, [execution, ...(runs.get(wf.id) || [])]);
      return execution;
    }
    default:
      throw new Error(`perintah tidak dikenal: ${name}`);
  }
}
