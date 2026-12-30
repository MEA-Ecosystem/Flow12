import Approvals from "./Approvals";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  Background,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useEdgesState,
  useNodesState,
  useReactFlow,
  useStore,
} from "@xyflow/react";
import { api, canUseFiles, isTauri, pickOpenPath, pickSavePath } from "./api";
import { findSharedBranch, newNode, toFlow, toWorkflow, wouldCycle } from "./convert";
import { KINDS, PALETTE, TRIGGERS, outputsOf } from "./kinds";
import StepNode from "./StepNode";
import { WorkflowsContext } from "./WorkflowsContext";
import { buildTree, flattenTree, parentsMap } from "./workflowTree";
import Inspector from "./Inspector";
import LiveLog, { useLiveLog } from "./LiveLog";
import { latestLiveRun } from "./liveRows";
import { TEMPLATES } from "./templates";
import { AlarmBanner } from "./Alerts";
import Settings from "./Settings";
import About from "./About";
import UpdatePrompt from "./UpdatePrompt";
import Secrets from "./Secrets";
import FloatingPanel, { usePanel } from "./FloatingPanel";
import CommandSearch from "./CommandSearch";
import Shortcuts from "./Shortcuts";
import TerminalPanel from "./TerminalPanel";
import WindowControls from "./WindowControls";
import Icon from "./icons";
import "./shadow.css";

const nodeTypes = { step: StepNode };
const WAKTU = new Intl.DateTimeFormat("id-ID", { dateStyle: "short", timeStyle: "medium" });
const JAM = new Intl.DateTimeFormat("en-GB", { timeStyle: "medium" });
const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
const errText = (e) => (typeof e === "string" ? e : e?.message || String(e));
const isTypingTarget = (el) => el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);

const CONSOLE_MIN = 52;
const CONSOLE_OPEN = 270;

/** Lama eksekusi dalam detik, dihitung dari mulai sampai langkah terakhir selesai. */
function runSeconds(run) {
  if (!run?.steps?.length) return null;
  const end = Math.max(...run.steps.map((s) => new Date(s.finished_at).getTime()).filter(Number.isFinite));
  const ms = end - new Date(run.started_at).getTime();
  return Number.isFinite(ms) && ms >= 0 ? ms / 1000 : null;
}

/* ===================================================================
   Menu titik tiga (dropdown kecil)
   =================================================================== */
function Menu({ children, label = "Menu lain", icon = "more", align = "right", className = "" }) {
  const [open, setOpen] = useState(false);
  const ref = useRef(null);
  useEffect(() => {
    if (!open) return undefined;
    const off = (e) => {
      if (e.type === "keydown" ? e.key === "Escape" : !ref.current?.contains(e.target)) setOpen(false);
    };
    window.addEventListener("pointerdown", off);
    window.addEventListener("keydown", off);
    return () => {
      window.removeEventListener("pointerdown", off);
      window.removeEventListener("keydown", off);
    };
  }, [open]);
  return (
    <div className="menu" ref={ref}>
      <button className={`icon-btn ${className}`} onClick={() => setOpen((v) => !v)} title={label} aria-label={label} aria-haspopup="menu" aria-expanded={open}>
        <Icon name={icon} size={icon === "more" ? 18 : 16} />
      </button>
      {open && (
        <div className={`menu-pop ${align === "left" ? "menu-pop-left" : ""}`} role="menu" onClick={() => setOpen(false)}>
          {children}
        </div>
      )}
    </div>
  );
}

/* ===================================================================
   Editor
   =================================================================== */
function Editor({ workflow, theme, shadow, onShadow, barSlot, onSaved, onDeleted, onDirty, onShortcuts, onImport, onTerminal }) {
  const flow = useReactFlow();
  const zoom = useStore((s) => s.transform[2]);
  const [canvasEl, setCanvasEl] = useState(null);
  const [nodes, setNodes, onNodesChange] = useNodesState([]);
  const [edges, setEdges, onEdgesChange] = useEdgesState([]);
  const [name, setName] = useState("");
  const [enabled, setEnabled] = useState(true);
  const [pendingReview, setPendingReview] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [saveState, setSaveState] = useState("saved"); // "saved" | "saving" | "unsaved"
  const [message, setMessage] = useState(null);
  const [busy, setBusy] = useState(false);
  const [runs, setRuns] = useState([]);
  const live = useLiveLog(workflow.id);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [hist, setHist] = useState({ u: 0, r: 0 });
  const [libQuery, setLibQuery] = useState("");
  const [minimap, setMinimap] = useState(() => {
    try {
      return localStorage.getItem("flow12.minimap") === "1";
    } catch {
      return false;
    }
  });

  // Panel mengambang
  const [libraryOpen, setLibraryOpen] = useState(true);
  const [inspectorOpen, setInspectorOpen] = useState(false);
  const [cmdOpen, setCmdOpen] = useState(false);
  const [panelOrder, setPanelOrder] = useState(["library", "inspector"]);
  const bringToFront = (id) => setPanelOrder((o) => [...o.filter((p) => p !== id), id]);
  const lib = usePanel("library", { dock: "left", w: 272, h: 540 });
  const insp = usePanel("inspector", { dock: "right", w: 348, h: 520 });

  // Execution console (bawah, tinggi bisa diubah)
  const [consoleTab, setConsoleTab] = useState("overview");
  const [consoleHeight, setConsoleHeight] = useState(CONSOLE_MIN);
  const consoleExpanded = consoleHeight > CONSOLE_MIN + 20;
  const consoleDrag = useRef(null);

  const base = useRef(workflow);
  const historyStack = useRef([]);
  const futureStack = useRef([]);
  const skipHistory = useRef(false);
  const nodesRef = useRef(nodes);
  nodesRef.current = nodes;
  const fitRef = useRef(null);
  const draggingRef = useRef(false);

  // Penanda versi yang sedang tampil: simpanan dari editor ini tidak memuat ulang,
  // tapi perubahan dari luar (mis. AI lewat MCP) langsung diterapkan.
  const seen = useRef(null);
  useEffect(() => {
    const key = `${workflow.id}|${workflow.updated_at}`;
    if (seen.current === key) return;
    seen.current = key;
    const loaded = toFlow(workflow);
    base.current = workflow;
    setNodes(loaded.nodes);
    setEdges(loaded.edges);
    setName(workflow.name);
    setEnabled(workflow.enabled);
    setPendingReview(Boolean(workflow.pending_review));
    setDirty(false);
    setSaveState("saved");
    setMessage(null);
    setConfirmDelete(false);
    historyStack.current = [];
    futureStack.current = [];
    setHist({ u: 0, r: 0 });
    api.history({ id: workflow.id }).then(setRuns).catch(() => setRuns([]));
    setTimeout(() => fitRef.current?.(false), 220);
  }, [workflow.id, workflow.updated_at]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => onDirty(dirty), [dirty]); // eslint-disable-line react-hooks/exhaustive-deps

  // Pesan sukses hilang sendiri; pesan error menunggu ditutup.
  useEffect(() => {
    if (message?.kind !== "ok") return undefined;
    const t = setTimeout(() => setMessage(null), 4500);
    return () => clearTimeout(t);
  }, [message]);

  const selected = nodes.find((n) => n.selected);
  const picked = nodes.filter((n) => n.selected);
  const [report, setReport] = useState(null);
  const [dbg, setDbg] = useState(null); // keadaan sesi debug
  const [dbgInput, setDbgInput] = useState("");
  const debugging = Boolean(dbg?.paused);
  const [dbgReal, setDbgReal] = useState(false);
  const [askReal, setAskReal] = useState(false);
  // Pindah workflow: sesi lama dibuang.
  useEffect(() => {
    setDbg(null);
    setAskReal(false);
    api.debug_stop().catch(() => {});
  }, [workflow.id]);

  // Isi editor sebelum mode bayangan; dikembalikan saat keluar supaya editan uji tidak ikut tersimpan.
  const before = useRef(null);
  const clearMarks = (all) => all.map((n) => ({ ...n, data: { ...n.data, status: undefined } }));
  useEffect(() => {
    if (shadow) {
      before.current = { version: seen.current, nodes, edges, dirty, saveState, history: historyStack.current, future: futureStack.current };
      historyStack.current = [];
      futureStack.current = [];
      setHist({ u: 0, r: 0 });
      // Debug berefek nyata yang masih terbuka tidak boleh berlanjut di mode bayangan.
      if (dbgReal) {
        api.debug_stop().catch(() => {});
        setDbg(null);
        setDbgReal(false);
      }
      setNodes(clearMarks);
      setReport(null);
      setMessage(null);
      setConfirmDelete(false);
    } else if (before.current) {
      const old = before.current;
      before.current = null;
      // Kalau workflow diubah dari luar selama uji, versi barunya yang dipakai.
      if (old.version === seen.current) {
        setNodes(old.nodes);
        setEdges(old.edges);
        setDirty(old.dirty);
        setSaveState(old.saveState);
      } else {
        const loaded = toFlow(base.current);
        setNodes(loaded.nodes);
        setEdges(loaded.edges);
        setDirty(false);
        setSaveState("saved");
      }
      historyStack.current = old.history;
      futureStack.current = old.future;
      syncHist();
      setReport(null);
      setDbg(null);
      api.debug_stop().catch(() => {});
      setNodes((all) => all.map((n) => ({ ...n, data: { ...n.data, breakpoint: undefined } })));
      setConsoleTab("overview");
    }
  }, [shadow]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => () => void api.debug_stop().catch(() => {}), []);

  const breakpoints = () => nodes.filter((n) => n.data.breakpoint).map((n) => n.id);
  const showDebug = (state) => {
    setDbg(state);
    setDbgInput(state.input);
    const status = {};
    for (const s of state.steps) if (status[s.node_id] !== "failed") status[s.node_id] = s.status;
    if (state.paused) status[state.node_id] = "running";
    setNodes((all) => all.map((n) => ({ ...n, data: { ...n.data, status: status[n.id] } })));
    setConsoleTab("debug");
    setConsoleHeight((h) => (h < CONSOLE_OPEN ? CONSOLE_OPEN : h));
  };
  const stopRequested = useRef(false);
  const debugCall = async (call) => {
    if (busy) return;
    stopRequested.current = false;
    setBusy(true);
    setMessage(null);
    try {
      const state = await call();
      if (!stopRequested.current) showDebug(state);
    } catch (e) {
      setMessage({ kind: "error", text: errText(e) });
    } finally {
      setBusy(false);
    }
  };
  const debugStart = (real) => {
    setAskReal(false);
    setDbgReal(real);
    debugCall(() => api.debug_start({ workflow: build(), breakpoints: breakpoints(), real }));
  };
  const debugNext = (resume) =>
    debugCall(() => api.debug_next({ resume, input: dbgInput === dbg.input ? null : dbgInput, breakpoints: breakpoints() }));
  const debugStop = () => {
    stopRequested.current = true;
    api.debug_stop().catch(() => {});
    setDbg(null);
    setNodes(clearMarks);
    setConsoleTab(shadow ? "shadow" : "overview");
  };
  const toggleBreakpoint = (id) =>
    setNodes((all) => all.map((n) => (n.id === id ? { ...n, data: { ...n.data, breakpoint: !n.data.breakpoint } } : n)));

  const shadowRun = async () => {
    if (busy || debugging) return;
    setBusy(true);
    setMessage(null);
    try {
      const ids = picked.map((n) => n.id);
      const result = await api.shadow_run({ workflow: build(), nodes: ids });
      const status = {};
      for (const s of result.steps) if (status[s.node_id] !== "failed") status[s.node_id] = s.status;
      setNodes((all) => all.map((n) => ({ ...n, data: { ...n.data, status: status[n.id] } })));
      setReport(result);
      setConsoleTab("shadow");
      setConsoleHeight((h) => (h < CONSOLE_OPEN ? CONSOLE_OPEN : h));
    } catch (e) {
      setMessage({ kind: "error", text: errText(e) });
    } finally {
      setBusy(false);
    }
  };
  const touch = () => {
    setDirty(true);
    setSaveState("unsaved");
  };

  const snapshot = () => ({
    nodes: nodes.map((n) => ({ ...n, data: { ...n.data } })),
    edges: edges.map((e) => ({ ...e })),
  });
  const syncHist = () => setHist({ u: historyStack.current.length, r: futureStack.current.length });
  const pushHistory = () => {
    if (skipHistory.current) return;
    historyStack.current.push(snapshot());
    if (historyStack.current.length > 50) historyStack.current.shift();
    futureStack.current = [];
    syncHist();
  };
  const undo = () => {
    if (!historyStack.current.length) return;
    const prev = historyStack.current.pop();
    futureStack.current.push(snapshot());
    skipHistory.current = true;
    setNodes(prev.nodes);
    setEdges(prev.edges);
    skipHistory.current = false;
    syncHist();
    touch();
  };
  const redo = () => {
    if (!futureStack.current.length) return;
    const next = futureStack.current.pop();
    historyStack.current.push(snapshot());
    skipHistory.current = true;
    setNodes(next.nodes);
    setEdges(next.edges);
    skipHistory.current = false;
    syncHist();
    touch();
  };

  const patchNode = (id, patch) => {
    pushHistory();
    setNodes((all) => all.map((n) => (n.id === id ? { ...n, data: { ...n.data, ...patch } } : n)));
    if (patch.form) {
      // Jumlah jalur keluar bisa berubah (nilai Pilih jalur, jumlah jalur Parallel):
      // buang sambungan dari jalur yang sudah tidak ada.
      const valid = new Set(outputsOf(patch.form).map((o) => o.id));
      setEdges((all) => all.filter((e) => e.source !== id || valid.has(e.sourceHandle)));
    }
    touch();
  };

  const onConnect = useCallback(
    (c) => {
      if (c.source === c.target || wouldCycle(edges, c.source, c.target)) {
        setMessage({ kind: "error", text: "Sambungan ini membuat alur berputar, jadi ditolak." });
        return;
      }
      const proposed = [
        ...edges.filter((e) => !(e.source === c.source && e.sourceHandle === c.sourceHandle)),
        { id: `${c.source}:${c.sourceHandle}`, ...c },
      ];
      const shared = findSharedBranch(nodes, proposed);
      if (shared) {
        const name = nodes.find((n) => n.id === shared.node)?.data.label ?? "ini";
        setMessage({
          kind: "error",
          text: `Node "${name}" tidak bisa dipakai bersama oleh dua jalur yang berjalan sendiri-sendiri (isi Ulangi tiap item atau jalur Jalankan bersamaan). Beri tiap jalur node sendiri.`,
        });
        return;
      }
      pushHistory();
      setEdges(proposed);
      setMessage(null);
      touch();
    },
    [edges, nodes, setEdges], // eslint-disable-line react-hooks/exhaustive-deps
  );

  const addNode = (type, dropAt) => {
    pushHistory();
    let at = dropAt;
    if (!at) {
      const anchor = selected ?? nodes[nodes.length - 1];
      at = { x: (anchor?.position.x ?? 0) + 288, y: anchor?.position.y ?? 120 };
      while (nodes.some((n) => Math.abs(n.position.x - at.x) < 200 && Math.abs(n.position.y - at.y) < 90)) {
        at.y += 110;
      }
    }
    const node = newNode(type, at);
    setNodes((all) => [...all.map((n) => ({ ...n, selected: false })), { ...node, selected: true }]);
    setInspectorOpen(true);
    bringToFront("inspector");
    touch();
  };

  const duplicateNode = () => {
    if (!selected || selected.data.isEntry) return;
    pushHistory();
    const copy = newNode(selected.data.form.type, { x: selected.position.x + 40, y: selected.position.y + 120 });
    copy.data = { ...copy.data, run: { ...selected.data.run }, label: selected.data.label, form: { ...selected.data.form } };
    setNodes((all) => [...all.map((n) => ({ ...n, selected: false })), { ...copy, selected: true }]);
    touch();
  };

  const retype = (id, type) =>
    patchNode(id, {
      form: { type, ...KINDS[type].blank() },
      label: KINDS[type].title,
    });

  /** Satu workflow hanya punya satu pemicu, jadi memilih pemicu di Library
   *  mengganti jenis node pemicu yang ada (sambungan keluarnya tetap). */
  const entryType = nodes.find((n) => n.data.isEntry)?.data.form.type;
  const setTrigger = (type) => {
    const entry = nodes.find((n) => n.data.isEntry);
    if (!entry) return;
    if (entry.data.form.type !== type) retype(entry.id, type);
    setNodes((all) => all.map((n) => ({ ...n, selected: n.id === entry.id })));
    setInspectorOpen(true);
    bringToFront("inspector");
  };

  const removeNode = (id) => {
    pushHistory();
    setNodes((all) => all.filter((n) => n.id !== id));
    setEdges((all) => all.filter((e) => e.source !== id && e.target !== id));
    touch();
  };

  const build = () => ({
    ...toWorkflow(base.current, nodes, edges),
    name: name.trim() || "Tanpa nama",
    enabled,
  });

  const save = async () => {
    if (shadow) return false;
    // Node "Jalankan workflow" harus sudah memilih workflow; kalau tidak, daemon menolak seluruh simpanan.
    const unset = nodes.find((n) => n.data.form.type === "SubWorkflow" && !n.data.form.workflow_id);
    if (unset) {
      setMessage({ kind: "error", text: `Node "${unset.data.label}" belum memilih workflow yang dijalankan.` });
      setSaveState("unsaved");
      return false;
    }
    setSaveState("saving");
    try {
      const saved = await api.save_workflow({ workflow: build() });
      base.current = saved;
      seen.current = `${saved.id}|${saved.updated_at}`;
      setPendingReview(Boolean(saved.pending_review));
      setDirty(false);
      setSaveState("saved");
      onSaved(saved);
      return true;
    } catch (e) {
      setMessage({ kind: "error", text: errText(e) });
      setSaveState("unsaved");
      return false;
    }
  };

  // Titik lanjut yang menunggu konfirmasi "Ulang dari gagal".
  const [resumeAt, setResumeAt] = useState(null);
  useEffect(() => setResumeAt(null), [workflow.id, runs]);
  const askResume = async () => {
    try {
      if (dirty && !(await save())) return;
      setResumeAt(await api.resume_plan({ id: workflow.id }));
    } catch (e) {
      setMessage({ kind: "error", text: errText(e) });
    }
  };

  const run = async (resume = false) => {
    if (shadow) return shadowRun();
    if (busy) return;
    setBusy(true);
    setMessage(null);
    try {
      if (dirty && !(await save())) return;
      // Buka log langsung supaya kemajuan terlihat selama workflow berjalan.
      setConsoleTab("live");
      setConsoleHeight((h) => (h < CONSOLE_OPEN ? CONSOLE_OPEN : h));
      setResumeAt(null);
      const result = resume ? await api.resume_workflow({ id: workflow.id }) : await api.run_workflow({ id: workflow.id });
      // Node di dalam ForEach muncul berkali-kali; satu yang gagal berarti node itu gagal.
      const status = {};
      for (const s of result.steps) if (status[s.node_id] !== "failed") status[s.node_id] = s.status;
      setNodes((all) => all.map((n) => ({ ...n, data: { ...n.data, status: status[n.id] } })));
      setRuns(await api.history({ id: workflow.id }));
      setMessage({
        kind: result.status === "success" ? "ok" : "error",
        text: result.status === "success" ? "Selesai tanpa error." : "Eksekusi berhenti karena ada node yang gagal.",
      });
    } catch (e) {
      setMessage({ kind: "error", text: errText(e) });
    } finally {
      setBusy(false);
    }
  };

  const exportIt = async () => {
    if (!canUseFiles) {
      setMessage({ kind: "error", text: "Ekspor hanya tersedia di aplikasi desktop." });
      return;
    }
    try {
      if (dirty && !(await save())) return;
      const path = await pickSavePath(`${(name.trim() || "workflow").replace(/[\\/:*?"<>|]/g, "_")}.json`);
      if (!path) return;
      await api.export_workflow({ id: workflow.id, path });
      setMessage({ kind: "ok", text: "Workflow diekspor." });
    } catch (e) {
      setMessage({ kind: "error", text: errText(e) });
    }
  };

  const labels = useMemo(() => Object.fromEntries(nodes.map((n) => [n.id, n.data.label])), [nodes]);
  const lastRun = runs[0];

  // Eksekusi yang disaksikan sesi ini (termasuk yang dipicu jadwal/pantau file)
  // mewarnai node selagi berjalan: berputar saat jalan, hijau/merah saat selesai.
  const liveRun = useMemo(() => latestLiveRun(live.events, live.baseline), [live.events, live.baseline]);
  const liveSig = liveRun ? `${liveRun.runId}|${JSON.stringify(liveRun.statuses)}` : "";
  useEffect(() => {
    if (!liveRun || shadow) return;
    setNodes((all) => all.map((n) => ({ ...n, data: { ...n.data, status: liveRun.statuses[n.id] } })));
  }, [liveSig]); // eslint-disable-line react-hooks/exhaustive-deps
  // Node di dalam ForEach punya banyak langkah: tampilkan yang gagal, atau yang terakhir.
  const stepOf = (id) => {
    const all = lastRun?.steps.filter((s) => s.node_id === id) ?? [];
    return all.find((s) => s.status === "failed") ?? all[all.length - 1];
  };

  // Garis ikut hijau untuk jalur yang baru saja berhasil dilewati.
  const shownEdges = useMemo(() => {
    const st = Object.fromEntries(nodes.map((n) => [n.id, n.data.status]));
    return edges.map((e) => (st[e.source] === "success" && st[e.target] ? { ...e, className: "edge-ok" } : e));
  }, [nodes, edges]);

  /* ---------- Area kanvas yang tidak tertutup panel ---------- */
  const freeInsets = () => {
    const c = canvasEl.getBoundingClientRect();
    let left = 0;
    let right = 0;
    canvasEl.querySelectorAll('[data-avoid="panel"]').forEach((p) => {
      const r = p.getBoundingClientRect();
      if (!r.width) return;
      if ((r.left + r.right) / 2 < c.left + c.width / 2) left = Math.max(left, r.right - c.left + 16);
      else right = Math.max(right, c.right - r.left + 16);
    });
    return { c, left, right };
  };

  // Pas-kan seluruh workflow ke dalam area yang tidak tertutup panel.
  const fitFree = useCallback(
    (animate = true, attempt = 0) => {
      const list = nodesRef.current;
      if (!canvasEl || !list.length) return;
      const b = flow.getNodesBounds(list);
      if (!b.width) {
        if (attempt < 6) setTimeout(() => fitFree(animate, attempt + 1), 120);
        return;
      }
      const { c, left, right } = freeInsets();
      const side = 32;
      const top = 64;
      const bottom = 96;
      const availW = Math.max(c.width - left - right - side * 2, 160);
      const availH = Math.max(c.height - top - bottom, 120);
      const z = clamp(Math.min(availW / b.width, availH / b.height, 1), 0.3, 1.75);
      flow.setViewport(
        {
          x: left + side + (availW - b.width * z) / 2 - b.x * z,
          y: top + (availH - b.height * z) / 2 - b.y * z,
          zoom: z,
        },
        { duration: animate ? 300 : 0 },
      );
    },
    [canvasEl, flow], // eslint-disable-line react-hooks/exhaustive-deps
  );
  fitRef.current = fitFree;

  /* ---------- Jaga agar panel tidak menutupi node yang sedang diedit ---------- */
  const ensureVisible = useCallback(
    (attempt = 0) => {
      if (!canvasEl || draggingRef.current) return;
      const sel = nodesRef.current.find((n) => n.selected);
      if (!sel) return;
      const nodeEl = canvasEl.querySelector(`.react-flow__node[data-id="${CSS.escape(sel.id)}"]`);
      const nr = nodeEl?.getBoundingClientRect();
      if (!nr || nr.width === 0) {
        if (attempt < 4) setTimeout(() => ensureVisible(attempt + 1), 120);
        return;
      }
      const { c, left, right } = freeInsets();
      const PAD = 20;
      const obstacles = [...canvasEl.querySelectorAll("[data-avoid]")].map((o) => o.getBoundingClientRect()).filter((r) => r.width > 0 && r.height > 0);
      const hits = (r, o) => r.left < o.right + PAD && r.right > o.left - PAD && r.top < o.bottom + PAD && r.bottom > o.top - PAD;
      const inside = (r) => r.left >= c.left + PAD && r.right <= c.right - PAD && r.top >= c.top + PAD && r.bottom <= c.bottom - PAD;
      const ok = (r) => inside(r) && !obstacles.some((o) => hits(r, o));
      if (ok(nr)) return;

      const covered = obstacles.reduce((sum, o) => {
        const w = Math.min(nr.right, o.right) - Math.max(nr.left, o.left);
        const h = Math.min(nr.bottom, o.bottom) - Math.max(nr.top, o.top);
        return w > 0 && h > 0 ? sum + w * h : sum;
      }, 0);
      const mostlyHidden = covered > nr.width * nr.height * 0.35;

      const dxs = new Set([0]);
      const dys = new Set([0]);
      for (const o of obstacles) {
        dxs.add(o.left - PAD - nr.right);
        dxs.add(o.right + PAD - nr.left);
        dys.add(o.top - PAD - nr.bottom);
        dys.add(o.bottom + PAD - nr.top);
      }
      dxs.add(c.left + PAD - nr.left);
      dxs.add(c.right - PAD - nr.right);
      dys.add(c.top + PAD - nr.top);
      dys.add(c.bottom - PAD - nr.bottom);
      // Kalau node hampir tertutup, taruh di tengah area yang bebas.
      const centerDx = (c.left + left + (c.right - right)) / 2 - (nr.left + nr.right) / 2;
      if (mostlyHidden) {
        dxs.clear();
        dxs.add(centerDx);
      }

      let best = null;
      for (const dx of dxs) {
        for (const dy of dys) {
          const moved = { left: nr.left + dx, right: nr.right + dx, top: nr.top + dy, bottom: nr.bottom + dy };
          if (!ok(moved)) continue;
          const cost = Math.hypot(dx, dy);
          if (!best || cost < best.cost) best = { dx, dy, cost };
        }
      }
      if (!best && mostlyHidden) {
        // Cadangan: geser sesedikit mungkin.
        for (const dx of [0, ...[...obstacles].flatMap((o) => [o.left - PAD - nr.right, o.right + PAD - nr.left])]) {
          for (const dy of dys) {
            const moved = { left: nr.left + dx, right: nr.right + dx, top: nr.top + dy, bottom: nr.bottom + dy };
            if (!ok(moved)) continue;
            const cost = Math.hypot(dx, dy);
            if (!best || cost < best.cost) best = { dx, dy, cost };
          }
        }
      }
      if (!best || best.cost < 1) return;
      const vp = flow.getViewport();
      flow.setViewport({ x: vp.x + best.dx, y: vp.y + best.dy, zoom: vp.zoom }, { duration: 280 });
    },
    [canvasEl, flow], // eslint-disable-line react-hooks/exhaustive-deps
  );

  const settleTimer = useRef(null);
  const scheduleEnsure = useCallback(
    (delay = 160) => {
      clearTimeout(settleTimer.current);
      settleTimer.current = setTimeout(() => ensureVisible(), delay);
    },
    [ensureVisible],
  );
  useEffect(() => () => clearTimeout(settleTimer.current), []);
  useEffect(() => {
    scheduleEnsure(180);
  }, [selected?.id, libraryOpen, inspectorOpen]); // eslint-disable-line react-hooks/exhaustive-deps

  /* ---------- Perintah (Ctrl+K) ---------- */
  const toggleLibrary = () => setLibraryOpen((v) => !v);
  const toggleInspector = () => {
    if (!selected) return;
    setInspectorOpen((v) => !v);
  };
  const toggleConsole = () => setConsoleHeight((h) => (h > CONSOLE_MIN + 20 ? CONSOLE_MIN : CONSOLE_OPEN));
  const toggleMinimap = () =>
    setMinimap((v) => {
      try {
        localStorage.setItem("flow12.minimap", v ? "0" : "1");
      } catch {
        /* abaikan */
      }
      return !v;
    });
  const fit = () => fitFree(true);
  const resetPanels = () => {
    lib.reset();
    insp.reset();
    setLibraryOpen(true);
  };

  const allCommands = [
    ...PALETTE.flatMap(([, kinds]) =>
      kinds.map((k) => ({
        id: `add-${k}`,
        label: `Tambah node: ${KINDS[k].title}`,
        group: KINDS[k].group,
        icon: KINDS[k].icon,
        hint: "Node",
        action: () => addNode(k),
      })),
    ),
    { id: "run", label: "Jalankan workflow", group: "success", icon: "play", hint: "Ctrl+Enter", action: () => run() },
    { id: "save", label: "Simpan workflow", group: "default", icon: "download", hint: "Ctrl+S", action: save },
    { id: "dup", label: "Duplikat node terpilih", group: "default", icon: "copy", hint: "Ctrl+D", action: duplicateNode },
    { id: "undo", label: "Undo", group: "default", icon: "undo", hint: "Ctrl+Z", action: undo },
    { id: "redo", label: "Redo", group: "default", icon: "redo", hint: "Ctrl+Shift+Z", action: redo },
    { id: "fit", label: "Pas-kan tampilan kanvas", group: "default", icon: "fit", hint: "Ctrl+0", action: fit },
    { id: "lib", label: libraryOpen ? "Tutup Node Library" : "Buka Node Library", group: "default", icon: "library", hint: "Ctrl+Space", action: toggleLibrary },
    { id: "insp", label: inspectorOpen ? "Tutup Inspector" : "Buka Inspector", group: "default", icon: "sliders", hint: "Ctrl+I", action: toggleInspector },
    { id: "console", label: consoleExpanded ? "Perkecil Execution Console" : "Perbesar Execution Console", group: "default", icon: "terminalSquare", hint: "Ctrl+J", action: toggleConsole },
    { id: "term", label: "Buka / sembunyikan terminal", group: "default", icon: "terminalSquare", hint: "Ctrl+`", action: onTerminal },
    { id: "map", label: minimap ? "Sembunyikan peta mini" : "Tampilkan peta mini", group: "default", icon: "map", action: toggleMinimap },
    { id: "lib-l", label: "Tempel Node Library ke kiri", group: "default", icon: "dockLeft", action: () => { setLibraryOpen(true); lib.dockTo("left"); } },
    { id: "lib-r", label: "Tempel Node Library ke kanan", group: "default", icon: "dockRight", action: () => { setLibraryOpen(true); lib.dockTo("right"); } },
    { id: "insp-l", label: "Tempel Inspector ke kiri", group: "default", icon: "dockLeft", action: () => insp.dockTo("left") },
    { id: "insp-r", label: "Tempel Inspector ke kanan", group: "default", icon: "dockRight", action: () => insp.dockTo("right") },
    { id: "reset", label: "Kembalikan posisi panel", group: "default", icon: "sparkle", action: resetPanels },
    { id: "keys", label: "Pintasan keyboard", group: "default", icon: "keyboard", hint: "Ctrl+/", action: onShortcuts },
  ];

  const commands = shadow ? allCommands.filter((c) => !["save", "term"].includes(c.id)) : allCommands;

  useEffect(() => {
    const onKey = (e) => {
      // Kanvas tertutup halaman Pengaturan: pintasannya tidak boleh bekerja.
      if (document.querySelector(".settings-page")) return;
      // Di dalam terminal semua tombol milik terminal (Ctrl+K, Ctrl+J, Esc, dst).
      if (e.target?.closest?.(".term-panel")) return;
      if (e.key === "Escape" && !cmdOpen) {
        if (isTypingTarget(document.activeElement)) return;
        setNodes((all) => (all.some((n) => n.selected) ? all.map((n) => ({ ...n, selected: false })) : all));
        return;
      }
      const mod = e.ctrlKey || e.metaKey;
      if (!mod) return;
      const k = e.key.toLowerCase();
      if (e.code === "Space") {
        e.preventDefault();
        e.stopPropagation();
        toggleLibrary();
      } else if (k === "k") {
        e.preventDefault();
        e.stopPropagation();
        setCmdOpen(true);
      } else if (k === "s") {
        e.preventDefault();
        e.stopPropagation();
        save();
      } else if (e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        run();
      } else if (k === "i") {
        e.preventDefault();
        e.stopPropagation();
        toggleInspector();
      } else if (k === "j") {
        e.preventDefault();
        e.stopPropagation();
        toggleConsole();
      } else if (k === "0") {
        e.preventDefault();
        e.stopPropagation();
        fit();
      } else if (k === "d") {
        if (isTypingTarget(document.activeElement)) return;
        e.preventDefault();
        e.stopPropagation();
        duplicateNode();
      } else if ((k === "z" && e.shiftKey) || k === "y") {
        if (isTypingTarget(document.activeElement)) return;
        e.preventDefault();
        e.stopPropagation();
        redo();
      } else if (k === "z") {
        if (isTypingTarget(document.activeElement)) return;
        e.preventDefault();
        e.stopPropagation();
        undo();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shadow, busy, dirty, nodes, edges, name, enabled, cmdOpen, consoleHeight, libraryOpen, inspectorOpen]);

  const startConsoleResize = (e) => {
    e.preventDefault();
    document.body.classList.add("resizing");
    consoleDrag.current = { startY: e.clientY, startH: consoleHeight };
    const onMove = (ev) => {
      if (!consoleDrag.current) return;
      const delta = consoleDrag.current.startY - ev.clientY;
      const max = Math.round(window.innerHeight * 0.6);
      setConsoleHeight(Math.min(Math.max(consoleDrag.current.startH + delta, CONSOLE_MIN), max));
    };
    const onUp = () => {
      consoleDrag.current = null;
      document.body.classList.remove("resizing");
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      scheduleEnsure(120);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  const onDrop = (e) => {
    const type = e.dataTransfer.getData("application/flow12-node");
    if (!type || !KINDS[type]) return;
    e.preventDefault();
    const p = flow.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    addNode(type, { x: Math.round(p.x - 116), y: Math.round(p.y - 36) });
  };

  const q = libQuery.trim().toLowerCase();
  const filteredPalette = PALETTE.map(([title, kinds]) => [
    title,
    kinds.filter((k) => !q || KINDS[k].title.toLowerCase().includes(q) || KINDS[k].desc.toLowerCase().includes(q)),
  ]).filter(([, kinds]) => kinds.length);

  const saveMap = {
    saved: { label: "Tersimpan lokal", icon: "checkCircle", cls: "save-saved" },
    saving: { label: "Menyimpan…", icon: "loader", cls: "save-saving" },
    unsaved: { label: "Belum disimpan", icon: "alertCircle", cls: "save-unsaved" },
  };
  const sv = saveMap[saveState];

  const setStatus = (v) => {
    if (shadow || v === enabled) return;
    setEnabled(v);
    touch();
  };

  const topbar = (
    <>
      <div className="bar-title" title={shadow ? "Dalam mode bayangan" : undefined}>
        <div
          className={`state-seg ${enabled ? "is-on" : ""}`}
          role="radiogroup"
          aria-label="Status workflow"
          title={shadow ? "Dalam mode bayangan" : "Jadwal dan pantau folder hanya berjalan saat workflow aktif"}
        >
          <i className="state-thumb" />
          <button role="radio" aria-checked={enabled} className={enabled ? "on" : ""} onClick={() => setStatus(true)}>
            Aktif
          </button>
          <button role="radio" aria-checked={!enabled} className={!enabled ? "on" : ""} onClick={() => setStatus(false)}>
            Nonaktif
          </button>
        </div>
        <label className="title-field">
          <input
            className="title-input"
            aria-label="Nama workflow"
            value={name}
            readOnly={shadow}
            size={Math.min(Math.max(name.length, 8), 32)}
            onChange={(e) => {
              setName(e.target.value);
              touch();
            }}
          />
          <Icon name="pencil" size={14} />
        </label>
          {!shadow && <Menu label="Menu workflow" icon="chevronDown" align="left" className="icon-btn-sm">
            <button role="menuitem" onClick={save} disabled={saveState === "saving" || saveState === "saved"}>
              <Icon name="check" size={16} />
              Simpan
              <kbd>Ctrl</kbd>
              <kbd>S</kbd>
            </button>
            <button role="menuitem" onClick={onImport}>
              <Icon name="download" size={16} />
              Impor dari file…
              <kbd>Ctrl</kbd>
              <kbd>O</kbd>
            </button>
            <button role="menuitem" onClick={exportIt}>
              <Icon name="upload" size={16} />
              Ekspor sebagai .json
            </button>
            <button role="menuitem" onClick={onShortcuts}>
              <Icon name="keyboard" size={16} />
              Pintasan keyboard
              <kbd>Ctrl</kbd>
              <kbd>/</kbd>
            </button>
            <hr />
        {confirmDelete ? (
          <button role="menuitem" className="danger" onClick={(e) => { e.stopPropagation(); onDeleted(workflow.id); }}>
            <Icon name="trash" size={16} />
            Klik lagi untuk menghapus
          </button>
        ) : (
          <button role="menuitem" className="danger" onClick={(e) => { e.stopPropagation(); setConfirmDelete(true); }}>
            <Icon name="trash" size={16} />
            Hapus workflow
          </button>
        )}
          </Menu>}
      </div>

      <span className="bar-drag" data-tauri-drag-region />
      <button className="search-pill" onClick={() => setCmdOpen(true)} title="Cari node dan perintah (Ctrl+K)">
        <Icon name="search" size={16} />
        <span>Cari node atau perintah…</span>
        <kbd>Ctrl</kbd>
        <kbd>K</kbd>
      </button>
      <span className="bar-drag" data-tauri-drag-region />

      <button className={`save-pill ${sv.cls}`} onClick={save} disabled={shadow || saveState === "saving" || saveState === "saved"} title={shadow ? "Dalam mode bayangan" : "Status penyimpanan lokal (Ctrl+S)"}>
        <Icon name={sv.icon} size={15} className={saveState === "saving" ? "spin" : ""} />
        {shadow ? "Tidak disimpan" : sv.label}
      </button>
      <button className={`btn shadow-toggle ${shadow ? "is-on" : ""}`} onClick={() => onShadow(!shadow)} disabled={busy} aria-pressed={shadow} title={shadow ? "Keluar dari mode bayangan" : "Mode bayangan: uji tanpa efek nyata"}>
        <Icon name="incognito" size={16} />
        {shadow ? "Keluar" : "Bayangan"}
      </button>
      <button className={`btn btn-go ${busy ? "is-busy" : ""}`} onClick={() => run()} disabled={busy || debugging} title={shadow ? "Uji tanpa efek nyata (Ctrl+Enter). Shift+seret atau Ctrl+klik untuk memilih beberapa node" : "Jalankan workflow (Ctrl+Enter)"}>
        <span className="run-play"><Icon name="play" size={11} /></span>
        <span>{busy ? "Berjalan" : shadow && picked.length ? `Jalankan ${picked.length} node` : "Jalankan"}</span>
        <kbd className="run-kbd">Ctrl ↵</kbd>
      </button>
      <button
        className={`btn ${debugging || askReal ? "shadow-toggle is-on" : ""}`}
        onClick={() => {
          if (debugging) return debugStop();
          // Di mode normal debug berefek nyata, jadi minta klik kedua dulu.
          if (!shadow && !askReal) return setAskReal(true);
          debugStart(!shadow);
        }}
        onBlur={() => setAskReal(false)}
        disabled={busy && !debugging}
        title={debugging ? "Hentikan debug" : shadow ? "Debug node demi node, tanpa efek nyata" : "Debug node demi node, node benar-benar dijalankan"}
      >
        <Icon name="bug" size={15} />
        {debugging ? "Stop" : askReal && !shadow ? "Yakin?" : "Debug"}
      </button>
      {!shadow && !debugging && runs[0]?.status === "failed" && (
        <button className="btn" onClick={() => (resumeAt ? run(true) : askResume())} onBlur={() => setResumeAt(null)} disabled={busy} title="Node yang sudah berhasil tidak dijalankan lagi">
          {resumeAt ? `Lanjut dari "${resumeAt.label}"?` : "Ulang dari gagal"}
        </button>
      )}
    </>
  );

  return (
    <div className="editor">
      {barSlot && createPortal(topbar, barSlot)}

      <main className="canvas" ref={setCanvasEl}>
        <ReactFlow
          nodes={nodes.map((n) => (n.data.breakpoint ? { ...n, className: "has-breakpoint" } : n))}
          edges={shownEdges}
          nodeTypes={nodeTypes}
          onNodesChange={(c) => {
            onNodesChange(c);
            if (c.some((x) => x.type === "position" && x.dragging === false)) {
              pushHistory();
              touch();
            }
            if (c.some((x) => x.type === "remove")) touch();
          }}
          onEdgesChange={(c) => {
            onEdgesChange(c);
            if (c.some((x) => x.type === "remove")) touch();
          }}
          onConnect={onConnect}
          connectionRadius={36}
          onNodeClick={() => {
            setInspectorOpen(true);
            bringToFront("inspector");
          }}
          onNodeDragStart={() => {
            draggingRef.current = true;
            clearTimeout(settleTimer.current);
          }}
          onNodeDragStop={() => {
            setTimeout(() => {
              draggingRef.current = false;
            }, 50);
          }}
          proOptions={{ hideAttribution: true }}
          onDragOver={(e) => {
            if (e.dataTransfer.types.includes("application/flow12-node")) {
              e.preventDefault();
              e.dataTransfer.dropEffect = "copy";
            }
          }}
          onDrop={onDrop}
          deleteKeyCode={["Delete", "Backspace"]}
          colorMode={theme}
          multiSelectionKeyCode={["Control", "Meta"]}
          snapToGrid
          snapGrid={[12, 12]}
          minZoom={0.3}
          maxZoom={1.75}
          defaultEdgeOptions={{ animated: false }}
          fitViewOptions={{ padding: 0.35 }}
        >
          <Background variant="dots" gap={24} size={1.4} />
          {minimap && (
            <MiniMap
              pannable
              zoomable
              nodeBorderRadius={4}
              nodeColor={(n) => (KINDS[n.data?.form?.type]?.group === "logic" ? "var(--c-warning)" : "var(--c-accent)")}
            />
          )}
        </ReactFlow>

        {/* Toolbar kanvas: undo/redo, zoom, panel */}
        <div className="dock" data-avoid="toolbar">
          <button className="icon-btn" onClick={undo} disabled={!hist.u} title="Undo (Ctrl+Z)" aria-label="Undo">
            <Icon name="undo" size={17} />
          </button>
          <button className="icon-btn" onClick={redo} disabled={!hist.r} title="Redo (Ctrl+Shift+Z)" aria-label="Redo">
            <Icon name="redo" size={17} />
          </button>
          <i className="dock-sep" />
          <button className="icon-btn" onClick={() => flow.zoomOut({ duration: 160 })} title="Perkecil" aria-label="Perkecil">
            <Icon name="minus" size={16} />
          </button>
          <button className="zoom-read" onClick={() => flow.zoomTo(1, { duration: 200 })} title="Kembali ke 100%">
            {Math.round(zoom * 100)}%
          </button>
          <button className="icon-btn" onClick={() => flow.zoomIn({ duration: 160 })} title="Perbesar" aria-label="Perbesar">
            <Icon name="plus" size={16} />
          </button>
          <button className="icon-btn" onClick={fit} title="Pas-kan tampilan (Ctrl+0)" aria-label="Pas-kan tampilan">
            <Icon name="fit" size={17} />
          </button>
          <i className="dock-sep" />
          <button className={`icon-btn ${libraryOpen ? "is-on" : ""}`} onClick={toggleLibrary} title="Node Library (Ctrl+Space)" aria-pressed={libraryOpen} aria-label="Node Library">
            <Icon name="library" size={17} />
          </button>
          <button className={`icon-btn ${inspectorOpen && selected ? "is-on" : ""}`} onClick={toggleInspector} disabled={!selected} title="Inspector (Ctrl+I)" aria-pressed={Boolean(inspectorOpen && selected)} aria-label="Inspector">
            <Icon name="sliders" size={17} />
          </button>
          <button className={`icon-btn ${minimap ? "is-on" : ""}`} onClick={toggleMinimap} title="Peta mini" aria-pressed={minimap} aria-label="Peta mini">
            <Icon name="map" size={17} />
          </button>
        </div>

        {pendingReview && !enabled && (
          <div className="review-banner" role="note">
            <Icon name="alertCircle" size={17} />
            <span>
              Dibuat atau diubah oleh AI, atau diimpor, dan belum kamu setujui. Cek tiap node (terutama perintah, URL, dan
              skrip), lalu pilih <b>Aktif</b> di sini, atau setujui langsung lewat chat dengan AI-nya.
            </span>
          </div>
        )}

        {shadow && (
          <div className="shadow-badge" role="status">
            <Icon name="incognito" size={15} />
            Mode bayangan. Tidak ada yang dijalankan sungguhan atau disimpan.
          </div>
        )}

        {message && (
          <div className={`snack snack-${message.kind}`} role="status">
            <Icon name={message.kind === "ok" ? "checkCircle" : "alertCircle"} size={17} />
            <span>{message.text}</span>
            <button className="icon-btn icon-btn-sm" onClick={() => setMessage(null)} aria-label="Tutup pesan">
              <Icon name="x" size={14} />
            </button>
          </div>
        )}

        {!selected && !libraryOpen && (
          <div className="canvas-hint">
            Pilih node untuk membuka Inspector, atau tekan <kbd>Ctrl</kbd>
            <kbd>Space</kbd> untuk Node Library.
          </div>
        )}

        {libraryOpen && (
          <FloatingPanel
            id="library"
            panel={lib}
            title="Node Library"
            subtitle="Klik atau seret ke kanvas"
            icon="library"
            bounds={canvasEl}
            onClose={() => setLibraryOpen(false)}
            onSettle={() => scheduleEnsure(140)}
            zIndex={panelOrder.indexOf("library") + 4}
            onFocus={bringToFront}
          >
            <div className="lib">
              <label className="lib-search">
                <Icon name="search" size={15} />
                <input value={libQuery} onChange={(e) => setLibQuery(e.target.value)} placeholder="Cari node…" spellCheck={false} />
              </label>
              {(!q || TRIGGERS.some((k) => KINDS[k].title.toLowerCase().includes(q))) && (
                <section>
                  <h3>Pemicu</h3>
                  {TRIGGERS.filter((k) => !q || KINDS[k].title.toLowerCase().includes(q)).map((k) => (
                    <button
                      key={k}
                      className={`lib-item tone-${KINDS[k].group}`}
                      onClick={() => setTrigger(k)}
                      title={entryType === k ? "Pemicu yang sedang dipakai" : "Ganti pemicu workflow ini (satu workflow hanya punya satu pemicu)"}
                    >
                      <span className="chip">
                        <Icon name={KINDS[k].icon} size={17} />
                      </span>
                      <span className="lib-text">
                        <strong>{KINDS[k].title}</strong>
                        <small>{KINDS[k].desc}</small>
                      </span>
                    </button>
                  ))}
                </section>
              )}
              {filteredPalette.map(([title, kinds]) => (
                <section key={title}>
                  <h3>{title}</h3>
                  {kinds.map((k) => (
                    <button
                      key={k}
                      className={`lib-item tone-${KINDS[k].group}`}
                      onClick={() => addNode(k)}
                      draggable
                      onDragStart={(e) => {
                        e.dataTransfer.setData("application/flow12-node", k);
                        e.dataTransfer.effectAllowed = "copy";
                      }}
                    >
                      <span className="chip">
                        <Icon name={KINDS[k].icon} size={17} />
                      </span>
                      <span className="lib-text">
                        <strong>{KINDS[k].title}</strong>
                        <small>{KINDS[k].desc}</small>
                      </span>
                    </button>
                  ))}
                </section>
              ))}
              {!filteredPalette.length && q && !TRIGGERS.some((k) => KINDS[k].title.toLowerCase().includes(q)) && <p className="note">Tidak ada node yang cocok.</p>}
            </div>
          </FloatingPanel>
        )}

        {inspectorOpen && selected && (
          <FloatingPanel
            id="inspector"
            panel={insp}
            title={selected.data.label}
            subtitle={KINDS[selected.data.form.type].title}
            icon={KINDS[selected.data.form.type].icon}
            tone={KINDS[selected.data.form.type].group === "logic" ? "logic" : "accent"}
            bounds={canvasEl}
            onClose={() => setInspectorOpen(false)}
            onSettle={() => scheduleEnsure(140)}
            zIndex={panelOrder.indexOf("inspector") + 4}
            onFocus={bringToFront}
            footer={
              <>
                {(
                  <button className="btn btn-small" onClick={() => toggleBreakpoint(selected.id)} aria-pressed={Boolean(selected.data.breakpoint)}>
                    {selected.data.breakpoint ? "Hapus breakpoint" : "Breakpoint"}
                  </button>
                )}
                <button className="btn btn-small" onClick={duplicateNode} disabled={selected.data.isEntry} title="Duplikat (Ctrl+D)">
                  <Icon name="copy" size={15} />
                  Duplikat
                </button>
                <button className="btn btn-small btn-danger" onClick={() => removeNode(selected.id)} disabled={selected.data.isEntry} title={selected.data.isEntry ? "Node pemicu tidak bisa dihapus" : "Hapus node (Delete)"}>
                  <Icon name="trash" size={15} />
                  Hapus
                </button>
              </>
            }
          >
            <Inspector
              key={selected.id}
              node={selected}
              step={stepOf(selected.id)}
              onChange={(patch) => patchNode(selected.id, patch)}
              onRetype={(type) => retype(selected.id, type)}
            />
          </FloatingPanel>
        )}
      </main>

      <section className={`console ${consoleExpanded ? "is-expanded" : ""}`} style={{ height: consoleHeight }}>
        <div className="console-grip" onPointerDown={startConsoleResize} title="Seret untuk mengubah tinggi" />
        <header className="console-head">
          <button className="console-toggle" onClick={toggleConsole} title="Execution Console (Ctrl+J)" aria-expanded={consoleExpanded}>
            <span className={`status-orb ${liveRun?.running ? "orb-running" : lastRun ? `orb-${lastRun.status}` : ""}`}>
              {liveRun?.running ? (
                <Icon name="loader" size={14} className="spin" />
              ) : (
                <Icon name={lastRun?.status === "failed" ? "x" : lastRun ? "check" : "terminalSquare"} size={lastRun ? 13 : 15} strokeWidth={lastRun ? 3 : 1.8} />
              )}
            </span>
            <strong>Execution Console</strong>
            <Icon name={consoleExpanded ? "chevronDown" : "chevronUp"} size={16} />
          </button>
          {liveRun?.running && <span className="console-status st-running">Berjalan…</span>}
          {lastRun && !liveRun?.running && (
            <span className={`console-status st-${lastRun.status}`}>
              {lastRun.status === "success" ? "Berhasil" : "Gagal"}
              <i>·</i>
              {JAM.format(new Date(lastRun.started_at))}
            </span>
          )}
          <div className="tabs tabs-inline" role="tablist">
            {[
              ...(shadow ? [["shadow", "Bayangan"]] : []),
              ...(dbg ? [["debug", "Debug"]] : []),
              ["overview", "Ringkasan"],
              ["live", "Langsung"],
              ["history", "Riwayat"],
            ].map(([id, label]) => (
              <button
                key={id}
                role="tab"
                aria-selected={consoleTab === id}
                onClick={() => {
                  setConsoleTab(id);
                  setConsoleHeight((h) => (h < CONSOLE_OPEN ? CONSOLE_OPEN : h));
                }}
              >
                {label}
              </button>
            ))}
          </div>
          <span className="spacer" />
          <kbd>Ctrl</kbd>
          <kbd>J</kbd>
        </header>
        {consoleExpanded && (
          <div className={`console-body ${consoleTab === "live" ? "is-live" : ""}`}>
            {consoleTab === "debug" && dbg && (
              <div className="debug-panel">
                {dbgReal && <em className="st-failed">Efek nyata: setiap node yang dilanjutkan benar-benar dijalankan.</em>}
                <strong>{dbg.paused ? `Berhenti sebelum: ${dbg.label}` : dbg.status === "success" ? "Debug selesai" : "Debug selesai, ada node yang gagal"}</strong>
                {dbg.paused && (
                  <>
                    <label>
                      Input node ini (boleh diubah)
                      <textarea value={dbgInput} onChange={(e) => setDbgInput(e.target.value)} rows={3} spellCheck={false} />
                    </label>
                    <div className="debug-actions">
                      <button className="btn btn-small btn-primary" onClick={() => debugNext(false)} disabled={busy}>Lanjut 1 node</button>
                      <button className="btn btn-small" onClick={() => debugNext(true)} disabled={busy}>Sampai breakpoint</button>
                      <button className="btn btn-small" onClick={debugStop}>Stop</button>
                    </div>
                  </>
                )}
                {dbg.steps.length > 0 && <ShadowReport report={dbg} />}
              </div>
            )}
            {consoleTab === "shadow" && <ShadowReport report={report} />}
            {consoleTab === "overview" && <ConsoleOverview run={lastRun} labels={labels} />}
            {consoleTab === "live" && <LiveLog events={live.events} problem={live.problem} onClear={live.clear} />}
            {consoleTab === "history" && <History runs={runs} labels={labels} />}
          </div>
        )}
      </section>

      <CommandSearch open={cmdOpen} onClose={() => setCmdOpen(false)} commands={commands} />
    </div>
  );
}

function ShadowReport({ report }) {
  if (!report) {
    return (
      <div className="empty-state wide">
        <Icon name="incognito" size={20} />
        <strong>Belum diuji</strong>
        <span>Tekan Jalankan, atau pilih node dulu (Ctrl+klik untuk beberapa).</span>
      </div>
    );
  }
  return (
    <ol className="history shadow-report">
      {report.steps.map((s, i) => (
        <li key={i} className={`row-${s.status}`}>
          <strong>{s.label}</strong>
          <em className={`st-${s.status}`}> {s.status === "failed" ? "gagal" : s.plan ? "disimulasikan" : "dihitung"}</em>
          {s.plan && <pre>Akan {s.plan.slice(0, 600)}</pre>}
          {(!s.plan || s.output) && <pre>{s.output.slice(0, 600) || "(kosong)"}</pre>}
        </li>
      ))}
    </ol>
  );
}

function ConsoleOverview({ run, labels }) {
  if (!run) {
    return (
      <div className="empty-state wide">
        <Icon name="play" size={20} />
        <strong>Belum ada eksekusi</strong>
        <span>Tekan Jalankan, hasil tiap node muncul di sini.</span>
      </div>
    );
  }
  const secs = runSeconds(run);
  const ok = run.status === "success";
  return (
    <div className="overview">
      <div className={`overview-hero ${ok ? "is-ok" : "is-bad"}`}>
        <span className="big-orb">
          <Icon name={ok ? "check" : "x"} size={30} strokeWidth={2.6} />
        </span>
        <div>
          <strong>{ok ? "Workflow selesai dengan sukses" : "Workflow berhenti karena ada node yang gagal"}</strong>
          <small>
            {secs !== null && <>Waktu eksekusi {secs.toFixed(2)} dtk · </>}
            {run.steps.length} node dieksekusi
          </small>
        </div>
      </div>
      <ol className="timeline">
        {run.steps.map((s, i) => (
          <li key={i} className={`row-${s.status}`}>
            <span className="t-time">{JAM.format(new Date(s.finished_at))}</span>
            <span className={`dot dot-${s.status}`} />
            <strong>{labels[s.node_id] ?? s.label}</strong>
            <em>{s.status === "success" ? "Berhasil" : "Gagal"}</em>
            {s.output && <span className="t-out">{s.output.split("\n")[0].slice(0, 90)}</span>}
          </li>
        ))}
      </ol>
    </div>
  );
}

function History({ runs, labels }) {
  if (!runs.length) {
    return (
      <div className="empty-state wide">
        <Icon name="clock" size={20} />
        <strong>Belum ada riwayat</strong>
        <span>Setiap eksekusi tercatat di sini.</span>
      </div>
    );
  }
  return (
    <ol className="history">
      {runs.map((run) => (
        <li key={run.id}>
          <details open={run === runs[0]}>
            <summary>
              <span className={`dot dot-${run.status}`} />
              {WAKTU.format(new Date(run.started_at))}
              <em className={`st-${run.status}`}>{run.status === "success" ? "berhasil" : "gagal"}</em>
            </summary>
            <ul>
              {run.steps.map((s, i) => (
                <li key={i} className={`row-${s.status}`}>
                  <strong>{labels[s.node_id] ?? s.label}</strong>
                  <pre>{s.output.length > 600 ? `${s.output.slice(0, 600)}…` : s.output || "(kosong)"}</pre>
                </li>
              ))}
            </ul>
          </details>
        </li>
      ))}
    </ol>
  );
}

/* ===================================================================
   Beranda (pengganti halaman Welcome)
   =================================================================== */
/* Tombol "Workflow baru" dengan menu kecil: kosong, dari templat, atau impor dari file. */
function NewSplit({ onNew, onImport }) {
  const [open, setOpen] = useState(false);
  const ref = useRef(null);
  useEffect(() => {
    if (!open) return undefined;
    const off = (e) => {
      if (e.type === "keydown" ? e.key === "Escape" : !ref.current?.contains(e.target)) setOpen(false);
    };
    window.addEventListener("pointerdown", off);
    window.addEventListener("keydown", off);
    return () => {
      window.removeEventListener("pointerdown", off);
      window.removeEventListener("keydown", off);
    };
  }, [open]);
  return (
    <div className="new-split" ref={ref}>
      <button className="new-main" onClick={onNew}>
        <span className="new-plus">
          <Icon name="plus" size={15} strokeWidth={2.6} />
        </span>
        Workflow baru
      </button>
      <button className="new-more" onClick={() => setOpen((v) => !v)} aria-haspopup="menu" aria-expanded={open} aria-label="Opsi lainnya" title="Dari contoh atau impor">
        <Icon name="chevronDown" size={16} />
      </button>
      {open && (
        <div className="menu-pop menu-pop-left" role="menu" onClick={() => setOpen(false)}>
          <button role="menuitem" onClick={onNew}>
            <Icon name="plus" size={16} />
            Workflow kosong
          </button>
          <button role="menuitem" onClick={() => document.getElementById("templat")?.scrollIntoView({ behavior: "smooth", block: "center" })}>
            <Icon name="library" size={16} />
            Dari templat
          </button>
          <button role="menuitem" onClick={onImport}>
            <Icon name="download" size={16} />
            Impor dari file…
            <kbd>Ctrl</kbd>
            <kbd>O</kbd>
          </button>
        </div>
      )}
    </div>
  );
}

function Home({ list, onOpen, onTemplate, onNew, onImport }) {
  return (
    <div className="home">
      <section className="hero">
        <div className="hero-copy">
          <h1>Otomatisasi yang jalan di komputermu sendiri</h1>
          <p>Susun langkah di kanvas, sambungkan, lalu jalankan. Semua data tetap di perangkat ini.</p>
          <div className="hero-actions">
            <NewSplit onNew={onNew} onImport={onImport} />
          </div>
          <p className="hero-tip">
            Tekan <kbd>Ctrl</kbd>
            <kbd>K</kbd> di dalam workflow untuk mencari node, atau <kbd>Ctrl</kbd>
            <kbd>/</kbd> untuk semua pintasan.
          </p>
        </div>

        <div className="hero-stage" aria-hidden="true">
          <svg className="wires" viewBox="0 0 540 290" preserveAspectRatio="none">
            <path className="w-base" d="M164 81 C184 81 180 179 200 179" />
            <path className="w-base" d="M340 179 C360 179 356 93 376 93" />
            <path className="w-run r1" pathLength="1" d="M164 81 C184 81 180 179 200 179" />
            <path className="w-run r2" pathLength="1" d="M340 179 C360 179 356 93 376 93" />
          </svg>
          <div className="mini step-trigger">
            <span className="chip">
              <Icon name="bolt" size={16} />
            </span>
            <div>
              <b>Manual</b>
              <small>Pemicu</small>
            </div>
            <span className="mini-ok m1">
              <Icon name="check" size={11} strokeWidth={3.2} />
            </span>
          </div>
          <div className="mini step-logic">
            <span className="chip">
              <Icon name="braces" size={16} />
            </span>
            <div>
              <b>Olah data</b>
              <small>Logika</small>
            </div>
            <span className="mini-ok m2">
              <Icon name="check" size={11} strokeWidth={3.2} />
            </span>
          </div>
          <div className="mini step-action">
            <span className="chip">
              <Icon name="fileWrite" size={16} />
            </span>
            <div>
              <b>Tulis file</b>
              <small>Aksi</small>
            </div>
            <span className="mini-ok m3">
              <Icon name="check" size={11} strokeWidth={3.2} />
            </span>
          </div>
        </div>
      </section>

      {list.length > 0 && (
        <section className="home-section">
          <h2>Workflow kamu</h2>
          <div className="wf-grid">
            {list.map((w) => {
              const trig = KINDS[w.nodes[w.entry_node]?.kind.type];
              return (
                <button key={w.id} className="wf-card" onClick={() => onOpen(w.id)}>
                  <span className={`chip ${w.enabled ? "" : "is-off"}`}>
                    <Icon name={trig?.icon ?? "workflows"} size={18} />
                  </span>
                  <span className="wf-card-text">
                    <strong>{w.name}</strong>
                    <small>
                      {trig?.title ?? "Workflow"} · {Object.keys(w.nodes).length} node
                    </small>
                  </span>
                  <span className={`state-tag ${w.enabled ? "on" : ""}`}>
                    {w.enabled ? "Aktif" : w.pending_review ? "Perlu diperiksa" : "Nonaktif"}
                  </span>
                </button>
              );
            })}
          </div>
        </section>
      )}

      <section className="home-section">
        <h2 id="templat">Mulai dari templat</h2>
        <div className="tpl-grid">
          {TEMPLATES.map((t) => (
            <button key={t.title} className="tpl" onClick={() => onTemplate(t)}>
              <span className="tpl-chain" aria-hidden="true">
                {t.nodes.slice(0, 4).map((node, i) => {
                  const k = KINDS[node.kind.type];
                  return (
                    <span key={node.id} className="tpl-step">
                      {i > 0 && <i className="tpl-link" />}
                      <span className={`chip tone-${k.group}`}>
                        <Icon name={k.icon} size={15} />
                      </span>
                    </span>
                  );
                })}
              </span>
              <strong>{t.title}</strong>
              <span className="tpl-desc">{t.desc}</span>
              <span className="tpl-badge">{t.badge}</span>
            </button>
          ))}
        </div>
      </section>
    </div>
  );
}

// Inisial dari nama/username/email, dipakai sebagai fallback avatar
// (mis. profil belum selesai diambil, koneksi lambat, atau user memang
// tidak punya avatar_url maupun foto Google). Dua huruf dari dua kata
// pertama nama; satu huruf kalau cuma satu kata tersedia.
function initialsOf(profile) {
  const source = profile?.display_name || profile?.username || profile?.email || "";
  const parts = source.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return "?";
  if (parts.length === 1) return parts[0].slice(0, 1).toUpperCase();
  return (parts[0].slice(0, 1) + parts[1].slice(0, 1)).toUpperCase();
}

// Belum login -> ikon user generik. Sedang proses login -> ikon loading.
// Sudah login -> foto asli (avatar_url, sudah hasil gabungan DB + foto
// Google dari daemon) kalau ada, kalau tidak ada/belum selesai diambil
// -> inisial. Avatar TIDAK PERNAH tampil kosong/blank setelah login,
// minimal selalu ada inisial sebagai penanda "sudah masuk".
const PAGE_TITLES = { settings: "Pengaturan", secrets: "Secret", about: "Tentang" };

function AccountAvatar({ account, busy, size = 21 }) {
  if (busy) return <Icon name="loader" size={size} className="spin" />;
  if (!account?.loggedIn) return <Icon name="user" size={size} />;

  const avatarUrl = account.profile?.avatar_url;
  const initials = initialsOf(account.profile);
  if (!avatarUrl) {
    return (
      <span className="account-avatar-initials" style={{ width: size, height: size, fontSize: size * 0.48 }}>
        {initials}
      </span>
    );
  }
  // img dan span inisial dirender bersamaan (span tersembunyi lewat
  // CSS, lihat .account-avatar-img + .account-avatar-initials di
  // styles.css) -- kalau URL avatar gagal dimuat (link rusak, domain
  // Google diblokir jaringan, dst), onError menyembunyikan img dan
  // menampilkan inisial, alih-alih ikon gambar pecah.
  return (
    <>
      <img
        className="account-avatar-img"
        src={avatarUrl}
        alt=""
        width={size}
        height={size}
        onError={(e) => {
          e.currentTarget.style.display = "none";
          e.currentTarget.nextSibling.style.display = "flex";
        }}
      />
      <span
        className="account-avatar-initials"
        style={{ width: size, height: size, fontSize: size * 0.48, display: "none" }}
      >
        {initials}
      </span>
    </>
  );
}

export default function App() {
  const [list, setList] = useState([]);
  const [currentId, setCurrentId] = useState(null);
  const [daemon, setDaemon] = useState(null);
  // null = belum diperiksa; selain itu { loggedIn, profile } -- profile
  // bisa null walau loggedIn true (belum/sedang diambil, pakai fallback
  // inisial).
  const [account, setAccount] = useState(null);
  const [accountPop, setAccountPop] = useState(false);
  const [accountBusy, setAccountBusy] = useState(false);
  const [adding, setAdding] = useState(false);
  const [newName, setNewName] = useState("");
  const [notice, setNotice] = useState(null);
  const [dirty, setDirty] = useState(false);
  const [pendingId, setPendingId] = useState(undefined);
  const [drawer, setDrawer] = useState(false);
  const [daemonPop, setDaemonPop] = useState(false);
  // Preferensi UI: minta konfirmasi sebelum menyalakan/mematikan daemon (bawaan: langsung).
  const [confirmDaemon, setConfirmDaemon] = useState(() => {
    try {
      return localStorage.getItem("flow12.confirmDaemon") === "1";
    } catch {
      return false;
    }
  });
  useEffect(() => {
    try {
      localStorage.setItem("flow12.confirmDaemon", confirmDaemon ? "1" : "0");
    } catch {
      /* abaikan */
    }
  }, [confirmDaemon]);

  // Panel melayang (Pengaturan, Secret, Tentang) menutup saat klik di luar. Kalau form variable sedang
  // terbuka, panel dipertahankan (dan bergetar sebentar) supaya isian tidak hilang karena salah klik.
  const [nudge, setNudge] = useState(false);
  const closePage = () => {
    if (document.querySelector(".panel-float form")) {
      setNudge(true);
      setTimeout(() => setNudge(false), 320);
      return;
    }
    setPage(null);
  };
  const [page, setPage] = useState(null); // "settings" | "about" | "secrets" | null
  // Membuka atau membuat workflow (termasuk dari drawer) menutup Pengaturan.
  useEffect(() => setPage(null), [currentId]);
  const [daemonBusy, setDaemonBusy] = useState(false);
  const busyRef = useRef(false);
  const [shortcuts, setShortcuts] = useState(false);
  const [termOpen, setTermOpen] = useState(false);
  const [filter, setFilter] = useState("");
  // Cabang pohon yang ditutup di daftar workflow (kumpulan key; bawaannya terbuka semua).
  const [collapsed, setCollapsed] = useState(() => new Set());
  const [barSlot, setBarSlot] = useState(null);
  const [theme, setTheme] = useState(() => {
    try {
      return localStorage.getItem("flow12.theme") === "light" ? "light" : "dark";
    } catch {
      return "dark";
    }
  });

  const [shadow, setShadow] = useState(false);
  const shadowRef = useRef(false);
  shadowRef.current = shadow;
  const enterShadow = (on) => {
    if (on) {
      setPage(null);
      setDrawer(false);
      setTermOpen(false);
      setAccountPop(false);
      setDaemonPop(false);
      setShortcuts(false);
    }
    setShadow(on);
  };
  // Workflow yang sedang diuji hilang (mis. dihapus dari luar): keluar dari mode bayangan.
  useEffect(() => {
    if (shadow && !list.some((w) => w.id === currentId)) setShadow(false);
  }, [shadow, list, currentId]);
  // Beri tahu daemon/MCP, supaya AI ikut terkunci.
  useEffect(() => {
    api.shadow_mode({ active: shadow }).catch((e) => setNotice({ kind: "error", text: `AI belum terkunci: ${errText(e)}` }));
  }, [shadow]);
  /** Menu yang dikunci selama mode bayangan. */
  const blockLocked = (e) => {
    if (shadow && e.target.closest("[data-lock]")) {
      e.preventDefault();
      e.stopPropagation();
    }
  };
  const lock = (title) => ({ "data-lock": true, "aria-disabled": shadow || undefined, title: shadow ? "Dalam mode bayangan" : title });

  useEffect(() => {
    document.documentElement.dataset.theme = shadow ? "dark" : theme;
    if (shadow) document.documentElement.dataset.shadow = "1";
    else delete document.documentElement.dataset.shadow;
    try {
      localStorage.setItem("flow12.theme", theme);
    } catch {
      /* abaikan */
    }
  }, [theme, shadow]);

  const fail = (e) => setNotice({ kind: "error", text: errText(e) });

  const refresh = useCallback(async () => {
    try {
      setList(await api.list_workflows());
    } catch (e) {
      setNotice({ kind: "error", text: errText(e) });
    }
  }, []);

  useEffect(() => {
    refresh();
  }, [refresh]);

  // Workflow bisa dibuat/diubah dari luar aplikasi (AI lewat MCP), jadi daftar
  // dibaca ulang berkala. Daftar hanya diganti kalau ada yang berubah.
  useEffect(() => {
    let alive = true;
    const sig = (all) => all.map((w) => `${w.id}|${w.updated_at}|${w.enabled}|${w.pending_review}`).join(",");
    const poll = async () => {
      try {
        const next = await api.list_workflows();
        if (alive) setList((prev) => (sig(prev) === sig(next) ? prev : next));
      } catch {
        /* jaring pengaman; kegagalan sesaat diabaikan */
      }
    };
    const timer = setInterval(poll, 3000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    let alive = true;
    const poll = async () => {
      try {
        const res = await api.auth_status();
        if (alive) setAccount({ loggedIn: !!res.logged_in, profile: res.profile || null });
      } catch {
        if (alive) setAccount({ loggedIn: false, profile: null });
      }
    };
    poll();
    // Polling jadi jaring pengaman (mis. mock backend di browser biasa);
    // di dalam Tauri, hasil login juga masuk lebih cepat lewat event
    // flow12://login-result di bawah, tanpa menunggu interval ini.
    const timer = setInterval(poll, 3000);
    let unlisten;
    if (isTauri) {
      import("@tauri-apps/api/event").then(({ listen }) => {
        listen("flow12://login-result", (event) => {
          setAccountBusy(false);
          if (event.payload?.Ok !== undefined || event.payload === null) {
            poll();
          } else {
            const message = event.payload?.Err || "Login gagal.";
            setNotice({ kind: "error", text: message });
            poll();
          }
        }).then((fn) => {
          unlisten = fn;
        });
      });
    }
    return () => {
      alive = false;
      clearInterval(timer);
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    let alive = true;
    const poll = async () => {
      try {
        const up = await api.daemon_running();
        if (alive && !busyRef.current) setDaemon(up);
      } catch {
        if (alive && !busyRef.current) setDaemon(false);
      }
    };
    poll();
    const timer = setInterval(poll, 3000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    if (!notice || notice.kind !== "info") return undefined;
    const t = setTimeout(() => setNotice(null), 7000);
    return () => clearTimeout(t);
  }, [notice]);

  const current = list.find((w) => w.id === currentId);

  const go = (id) => {
    setPage(null);
    if (id === currentId) {
      setDrawer(false);
      return;
    }
    if (dirty && pendingId !== id) {
      setPendingId(id);
      setNotice({ kind: "info", text: "Ada perubahan yang belum disimpan. Klik sekali lagi untuk membuangnya." });
      return;
    }
    setPendingId(undefined);
    setNotice(null);
    setDirty(false);
    setCurrentId(id);
    setDrawer(false);
  };

  const create = async (e) => {
    e.preventDefault();
    try {
      const wf = await api.new_workflow({ name: newName.trim() || "Workflow baru" });
      setNewName("");
      setAdding(false);
      await refresh();
      go(wf.id);
    } catch (err) {
      fail(err);
    }
  };

  const startNew = () => {
    setDrawer(true);
    setAdding(true);
  };

  const fromTemplate = async (t) => {
    try {
      const blank = await api.new_workflow({ name: t.title });
      await api.save_workflow({
        workflow: {
          ...blank,
          enabled: t.enabled,
          entry_node: t.entry,
          nodes: Object.fromEntries(t.nodes.map((node) => [node.id, node])),
        },
      });
      await refresh();
      setDirty(false);
      setCurrentId(blank.id);
      if (!t.enabled) {
        setNotice({ kind: "info", text: "Templat ini nonaktif. Ganti semua teks GANTI_, periksa isinya, lalu aktifkan." });
      }
    } catch (err) {
      fail(err);
    }
  };

  const importFile = async () => {
    if (!canUseFiles) {
      setNotice({ kind: "error", text: "Impor hanya tersedia di aplikasi desktop." });
      return;
    }
    try {
      const path = await pickOpenPath();
      if (!path) return;
      const wf = await api.import_workflow({ path });
      await refresh();
      setDirty(false);
      setCurrentId(wf.id);
      setDrawer(false);
      setNotice({
        kind: "info",
        text: "Workflow diimpor dalam keadaan nonaktif. Periksa perintah dan jadwalnya sebelum mengaktifkan.",
      });
    } catch (err) {
      fail(err);
    }
  };

  const copyMcp = async () => {
    try {
      await navigator.clipboard.writeText(await api.mcp_config());
      setNotice({ kind: "info", text: "Konfigurasi MCP disalin. Tempel di pengaturan MCP aplikasi AI-mu." });
    } catch (e) {
      fail(e);
    }
  };

  // Buka halaman login MEA Ecosystem di browser default OS. Hasilnya
  // (sukses/gagal) datang lewat event flow12://login-result -- lihat
  // effect polling status login di atas.
  const openLogin = async () => {
    setAccountPop(false);
    setAccountBusy(true);
    try {
      await api.open_login();
    } catch (e) {
      setAccountBusy(false);
      fail(e);
    }
  };

  const logoutAccount = async () => {
    try {
      await api.auth_logout();
      setAccount({ loggedIn: false, profile: null });
      setAccountPop(false);
    } catch (e) {
      fail(e);
    }
  };

  // Optimistis: tampilan langsung berubah, lalu dicocokkan dengan status asli (cek cepat tiap 200 ms).
  const toggleDaemon = async () => {
    if (busyRef.current) return;
    const want = !daemon;
    busyRef.current = true;
    setDaemonBusy(true);
    setDaemon(want);
    try {
      await (want ? api.start_daemon() : api.stop_daemon());
      let actual = want;
      for (let i = 0; i < 10; i++) {
        actual = await api.daemon_running();
        if (actual === want) break;
        await new Promise((r) => setTimeout(r, 200));
      }
      setDaemon(actual);
      if (actual !== want) fail(want ? "Daemon belum bisa dinyalakan." : "Daemon belum bisa dihentikan.");
    } catch (e) {
      setDaemon(!want);
      fail(e);
    } finally {
      busyRef.current = false;
      setDaemonBusy(false);
    }
  };

  // Pintasan tingkat aplikasi
  const keyState = useRef({});
  keyState.current = { importFile, startNew };
  useEffect(() => {
    const onKey = (e) => {
      const mod = e.ctrlKey || e.metaKey;
      if (shadowRef.current && mod && ["`", "b", "n", "o"].includes(e.key.toLowerCase())) {
        e.preventDefault();
        return;
      }
      if (mod && (e.key === "`" || e.code === "Backquote")) {
        e.preventDefault();
        setTermOpen((v) => !v);
        return;
      }
      // Di dalam terminal semua tombol milik terminal (Ctrl+B, Ctrl+N, Esc, dst).
      if (e.target?.closest?.(".term-panel")) return;
      if (e.key === "Escape") {
        setDrawer(false);
        setDaemonPop(false);
        return;
      }
      if (!mod) return;
      const k = e.key.toLowerCase();
      if (k === "b") {
        e.preventDefault();
        setDrawer((v) => !v);
      } else if (k === "n") {
        e.preventDefault();
        keyState.current.startNew();
      } else if (k === "o") {
        e.preventDefault();
        keyState.current.importFile();
      } else if (e.key === "/" || e.key === "?") {
        e.preventDefault();
        setShortcuts((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const shown = list.filter((w) => w.name.toLowerCase().includes(filter.trim().toLowerCase()));
  const searching = filter.trim() !== "";
  // Tanpa pencarian, daftar tampil seperti folder: induk di atas, workflow anaknya bersarang di bawah.
  const treeRows = useMemo(() => flattenTree(buildTree(list), collapsed), [list, collapsed]);
  const parents = useMemo(() => parentsMap(list), [list]);
  const toggleBranch = (key) =>
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  // Dibaca lewat ref supaya konteks tidak berganti tiap render (go bergantung pada keadaan lain).
  const goRef = useRef(go);
  goRef.current = go;
  const workflowsCtx = useMemo(() => ({ list, currentId, open: (id) => goRef.current(id) }), [list, currentId]);

  return (
    <div className="app">
      <Approvals />
      <nav className="rail" aria-label="Navigasi utama" onClickCapture={blockLocked}>
        <div className="rail-logo" data-tauri-drag-region>
          <img src="/icon.svg" alt="Flow12" draggable="false" />
        </div>
        <button className={`rail-btn ${!current && !drawer && !page ? "is-active" : ""}`} onClick={() => { setPage(null); go(null); }} {...lock("Beranda, contoh, dan cara pakai")}>
          <Icon name="home" size={21} />
          <span>Beranda</span>
        </button>
        <button className={`rail-btn ${drawer ? "is-active" : ""}`} onClick={() => { setPage(null); setDrawer((v) => !v); }} {...lock("Daftar workflow (Ctrl+B)")} aria-expanded={drawer}>
          <Icon name="workflows" size={21} />
          <span>Workflow</span>
        </button>
        <button className={`rail-btn ${termOpen ? "is-active" : ""}`} onClick={() => setTermOpen((v) => !v)} {...lock("Terminal (Ctrl+`)")} aria-pressed={termOpen}>
          <Icon name="terminalSquare" size={21} />
          <span>Terminal</span>
        </button>

        <button className={`rail-btn ${page === "secrets" ? "is-active" : ""}`} onClick={() => { setDrawer(false); setPage((p) => (p === "secrets" ? null : "secrets")); }} {...lock("Secret: variable global untuk workflow (mis. password SMTP, API key)")}>
          <Icon name="key" size={21} />
          <span>Secret</span>
        </button>
        <button className={`rail-btn ${page === "settings" ? "is-active" : ""}`} onClick={() => { setDrawer(false); setPage((p) => (p === "settings" ? null : "settings")); }} {...lock("Pengaturan")}>
          <Icon name="settings" size={21} />
          <span>Pengaturan</span>
        </button>
        <button className={`rail-btn ${page === "about" ? "is-active" : ""}`} onClick={() => { setDrawer(false); setPage((p) => (p === "about" ? null : "about")); }} {...lock("Tentang")}>
          <Icon name="about" size={21} />
          <span>Tentang</span>
        </button>

        <span className="rail-spacer" />

        <button className="rail-btn" onClick={() => setShortcuts(true)} title="Pintasan keyboard (Ctrl+/)">
          <Icon name="keyboard" size={21} />
          <span>Pintasan</span>
        </button>
        <button className="rail-btn" onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))} {...lock(theme === "dark" ? "Pakai tema terang" : "Pakai tema gelap")}>
          <Icon name={theme === "dark" ? "sun" : "moon"} size={21} />
          <span>{theme === "dark" ? "Terang" : "Gelap"}</span>
        </button>
        <button
          className={`rail-btn rail-account ${account?.loggedIn ? "is-up" : ""}`}
          onClick={() => (account?.loggedIn ? setAccountPop((v) => !v) : openLogin())}
          disabled={accountBusy}
          {...lock(account?.loggedIn ? "Akun MEA Ecosystem" : "Masuk dengan akun MEA Ecosystem")}
          aria-expanded={account?.loggedIn ? accountPop : undefined}
        >
          <AccountAvatar account={account} busy={accountBusy} size={21} />
          <span>{account?.loggedIn ? "Akun" : "Masuk"}</span>
        </button>
        <button
          className={`rail-btn rail-daemon ${daemon ? "is-up" : daemon === false ? "is-down" : ""} ${daemonBusy ? "is-busy" : ""}`}
          onClick={() => (confirmDaemon ? setDaemonPop((v) => !v) : toggleDaemon())}
          disabled={daemon === null}
          {...lock(daemon === null ? "Memeriksa daemon…" : daemon ? "Daemon aktif. Klik untuk mematikan" : "Daemon mati. Klik untuk menyalakan")}
          aria-label="Daemon"
          aria-pressed={daemon === null ? undefined : daemon}
          aria-expanded={confirmDaemon ? daemonPop : undefined}
        >
          <Icon name="power" size={21} />
          <span>Daemon</span>
        </button>
      </nav>

      <div className="main">
        <header className="titlebar" data-tauri-drag-region>
          <div className="bar-slot" ref={setBarSlot} data-tauri-drag-region />
          {!current && <span className="bar-drag" data-tauri-drag-region />}
          <WindowControls />
        </header>
        <div className="stage">
          {current ? (
            <WorkflowsContext.Provider value={workflowsCtx}>
            <ReactFlowProvider>
              <Editor
                workflow={current}
                theme={shadow ? "dark" : theme}
                shadow={shadow}
                onShadow={enterShadow}
                barSlot={barSlot}
                onDirty={setDirty}
                onShortcuts={() => setShortcuts(true)}
                onImport={importFile}
                onTerminal={() => !shadow && setTermOpen((v) => !v)}
                onSaved={(saved) => setList((all) => all.map((w) => (w.id === saved.id ? saved : w)))}
                onDeleted={async (id) => {
                  try {
                    await api.delete_workflow({ id });
                  } catch (e) {
                    // Mis. workflow ini masih dipakai sebagai anak oleh workflow lain.
                    fail(e);
                    return;
                  }
                  setDirty(false);
                  setCurrentId(null);
                  refresh();
                }}
              />
            </ReactFlowProvider>
            </WorkflowsContext.Provider>
          ) : (
            <Home list={list} onOpen={go} onTemplate={fromTemplate} onNew={startNew} onImport={importFile} />
          )}
        </div>
        <TerminalPanel open={termOpen} onClose={() => setTermOpen(false)} theme={theme} />
      </div>

      {drawer && (
        <>
          <div className="scrim" onClick={() => setDrawer(false)} />
          <aside className="drawer" aria-label="Daftar workflow">
            <header>
              <h2>Workflow</h2>
              <span className="spacer" />
              <button className="icon-btn icon-btn-sm" onClick={importFile} title="Impor dari file .json (Ctrl+O)" aria-label="Impor">
                <Icon name="download" size={16} />
              </button>
              <button className="btn btn-small btn-primary" onClick={() => setAdding(true)} title="Workflow baru (Ctrl+N)">
                <Icon name="plus" size={14} strokeWidth={2.4} />
                Baru
              </button>
            </header>
            {adding && (
              <form className="new-form" onSubmit={create}>
                <input autoFocus placeholder="Nama workflow" value={newName} onChange={(e) => setNewName(e.target.value)} onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), setAdding(false))} />
                <button className="btn btn-run btn-small">Buat</button>
              </form>
            )}
            {list.length > 5 && (
              <label className="lib-search drawer-search">
                <Icon name="search" size={15} />
                <input value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Cari workflow…" spellCheck={false} />
              </label>
            )}
            <ul className="wf-list">
              {(searching ? shown.map((w) => ({ wf: w, key: w.id, depth: 0, hasChildren: false, open: false })) : treeRows).map(({ wf: w, key, depth, hasChildren, open }) => {
                const trig = KINDS[w.nodes[w.entry_node]?.kind.type];
                const usedIn = parents.get(w.id)?.length ?? 0;
                const inside = hasChildren ? Object.values(w.nodes).filter((n) => n.kind.type === "SubWorkflow").length : 0;
                return (
                  <li key={key} className="wf-row" style={{ paddingLeft: depth * 18 }}>
                    {hasChildren ? (
                      <button className="wf-caret" onClick={() => toggleBranch(key)} aria-expanded={open} aria-label={open ? "Tutup isi workflow" : "Buka isi workflow"} title={open ? "Tutup isinya" : "Buka isinya"}>
                        <Icon name={open ? "chevronDown" : "chevronRight"} size={15} />
                      </button>
                    ) : (
                      <span className="wf-caret-gap" aria-hidden="true" />
                    )}
                    <button className={w.id === currentId ? "is-current" : ""} onClick={() => go(w.id)}>
                      <span className={`chip ${w.enabled ? "" : "is-off"}`}>
                        <Icon name={hasChildren ? "folder" : (trig?.icon ?? "workflows")} size={16} />
                      </span>
                      <span className="wf-text">
                        <span className="wf-name">{w.name}</span>
                        <span className="wf-meta">
                          {w.enabled ? trig?.title : w.pending_review ? "Perlu diperiksa" : "Nonaktif"}
                          {usedIn > 1 && <span> · dipakai di {usedIn} workflow</span>}
                          {depth === 0 && inside > 0 && <span> · {inside} langkah workflow</span>}
                          {w.id === currentId && dirty && <span className="unsaved"> · belum disimpan</span>}
                        </span>
                      </span>
                    </button>
                  </li>
                );
              })}
              {!shown.length && <li className="empty">{list.length ? "Tidak ada yang cocok." : "Belum ada workflow. Mulai dari templat di Beranda."}</li>}
            </ul>
          </aside>
        </>
      )}

      {accountPop && (
        <>
          <div className="scrim scrim-clear" onClick={() => setAccountPop(false)} />
          <div className="pop account-pop" role="dialog" aria-label="Akun MEA Ecosystem">
            <span className="account-pop-avatar">
              <AccountAvatar account={account} size={32} />
            </span>
            <div>
              <strong>{account?.profile?.display_name || account?.profile?.username || "Masuk"}</strong>
              <small>{account?.profile?.email || "Akun MEA Ecosystem terhubung. Diperlukan untuk fitur MCP jarak jauh."}</small>
            </div>
            <button className="btn btn-small" onClick={logoutAccount}>
              <Icon name="logout" size={13} />
              Keluar
            </button>
          </div>
        </>
      )}

      {daemonPop && (
        <>
          <div className="scrim scrim-clear" onClick={() => setDaemonPop(false)} />
          <div className="pop daemon-pop" role="alertdialog" aria-label="Konfirmasi daemon">
            <span className={`status-orb ${daemon ? "orb-success" : "orb-failed"}`}>
              <Icon name="power" size={13} strokeWidth={3} />
            </span>
            <div>
              <strong>{daemon ? "Matikan daemon?" : "Nyalakan daemon?"}</strong>
              <small>{daemon ? "Jadwal dan pantau folder berhenti sampai daemon dinyalakan lagi." : "Jadwal dan pantau folder akan berjalan lagi."}</small>
            </div>
            <div className="pop-actions">
              <button className="btn btn-small" onClick={() => setDaemonPop(false)}>
                Batal
              </button>
              <button
                className="btn btn-small btn-primary"
                autoFocus
                onClick={() => {
                  setDaemonPop(false);
                  toggleDaemon();
                }}
              >
                {daemon ? "Matikan" : "Nyalakan"}
              </button>
            </div>
          </div>
        </>
      )}

      {notice && (
        <div className={`toast ${notice.kind === "info" ? "toast-info" : "toast-error"}`} role="alert">
          <Icon name={notice.kind === "info" ? "info" : "alertCircle"} size={18} />
          <span>{notice.text}</span>
          <button className="icon-btn icon-btn-sm" onClick={() => setNotice(null)} aria-label="Tutup">
            <Icon name="x" size={14} />
          </button>
        </div>
      )}

      {page && (
        <>
          <div className="scrim scrim-clear panel-scrim" onClick={closePage} />
          <aside className={`panel-float ${nudge ? "is-nudge" : ""}`} role="dialog" aria-label={PAGE_TITLES[page]}>
            <header className="panel-float-head">
              <strong>{PAGE_TITLES[page]}</strong>
              <button className="icon-btn icon-btn-sm" onClick={closePage} aria-label="Tutup">
                <Icon name="x" size={16} />
              </button>
            </header>
            <div className="panel-float-body">
              {page === "about" && <About onClose={() => setPage(null)} />}
              {page === "secrets" && <Secrets onClose={() => setPage(null)} onError={fail} />}
              {page === "settings" && (
                <Settings onClose={() => setPage(null)} onError={fail} onCopyMcp={copyMcp} confirmDaemon={confirmDaemon} onConfirmDaemon={setConfirmDaemon} />
              )}
            </div>
          </aside>
        </>
      )}

      {shadow && <div className="shadow-sweep" aria-hidden="true" />}
      <AlarmBanner />
      <UpdatePrompt />
      <Shortcuts open={shortcuts} onClose={() => setShortcuts(false)} />
    </div>
  );
}
