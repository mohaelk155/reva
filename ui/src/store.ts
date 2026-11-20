// Estado global de la UI (Zustand).
import { create } from "zustand";
import { listen } from "@tauri-apps/api/event";
import { api, AuditEvent, AuditReport, CgRequest, DiffResult, errText, Finding, FnView, Inspect, Meta, PyInfo, PyResult, Tree } from "./ipc";

export type CenterTab = "audit" | "diff" | "disasm" | "pseudo" | "graph" | "functions" | "strings" | "classes" | "notes" | "info";

export const STAGE_TITLES = [
  "Formato y estructura", "Símbolos y exportaciones", "Clases y objetos", "Funciones y flujo de control",
  "Strings y referencias", "Grafo de llamadas", "Puntos de entrada", "Recursos y assets",
  "Criptografía y secretos", "Red y endpoints", "Persistencia", "Alteraciones de control",
  "Detección de ofuscación", "Informe consolidado",
];
export type StageState = { status: "pending" | "running" | "done"; ms?: number; findings?: number };
export type Dialog =
  | { kind: "goto" }
  | { kind: "rename"; addr: string; current: string }
  | { kind: "comment"; addr: string; current: string }
  | { kind: "xrefs"; addr: string }
  | { kind: "export" }
  | { kind: "emulate"; addr: string; name: string; callSite?: string }
  | null;

interface Toast { id: number; text: string; error?: boolean }
export interface ConLine { kind: "in" | "out" | "err" | "info"; text: string }

interface State {
  meta: Meta | null;
  tree: Tree | null;
  loading: string | null;
  tab: CenterTab;
  view: FnView | null;
  /** Dirección seleccionada (línea o elemento). */
  selected: string | null;
  inspect: Inspect | null;
  history: string[];
  future: string[];
  dialog: Dialog;
  toasts: Toast[];
  /** Incrementa para forzar recarga de listas tras renombrar. */
  rev: number;
  /** ANALIZAR TODO */
  audit: AuditReport | null;
  auditRunning: boolean;
  auditStages: StageState[];
  auditLive: Finding[];
  analyzeAll: () => Promise<void>;
  /** Diff con otra versión */
  diff: DiffResult | null;
  diffBusy: boolean;
  openDiff: (path: string) => Promise<void>;
  closeDiff: () => Promise<void>;
  /** Grafos */
  graphMode: "cfg" | "calls";
  cg: CgRequest;
  setGraphMode: (m: "cfg" | "calls") => void;
  setCg: (r: Partial<CgRequest>) => void;
  /** Consola Python */
  consoleOpen: boolean;
  con: ConLine[];
  pyRunning: boolean;
  py: PyInfo | null;
  toggleConsole: (open?: boolean) => void;
  conAppend: (l: ConLine) => void;
  conClear: () => void;
  pyRun: (what: { code: string } | { file: string }) => Promise<void>;
  /** jumpto() pedido por un script en curso: se aplica al terminar. */
  pyJump: (addr: string) => void;

  open: (path: string) => Promise<void>;
  goTo: (addr: string, opts?: { noHistory?: boolean }) => Promise<void>;
  select: (addr: string) => Promise<void>;
  back: () => void;
  forward: () => void;
  setTab: (t: CenterTab) => void;
  setDialog: (d: Dialog) => void;
  toast: (text: string, error?: boolean) => void;
  refresh: () => Promise<void>;
}

let toastId = 0;
let pendingJump: string | null = null;

/** La consola guarda como mucho ~1 MB de texto. */
function trimCon(c: ConLine[]): ConLine[] {
  let total = 0;
  for (let i = c.length - 1; i >= 0; i--) {
    total += c[i].text.length;
    if (total > 1_000_000) return [{ kind: "info", text: "… (salida anterior recortada)" }, ...c.slice(i + 1)];
  }
  return c;
}

export const useStore = create<State>((set, get) => ({
  meta: null,
  tree: null,
  loading: null,
  tab: "disasm",
  view: null,
  selected: null,
  inspect: null,
  history: [],
  future: [],
  dialog: null,
  toasts: [],
  rev: 0,
  audit: null,
  auditRunning: false,
  auditStages: STAGE_TITLES.map(() => ({ status: "pending" })),
  auditLive: [],
  diff: null,
  diffBusy: false,
  async openDiff(path) {
    set({ diffBusy: true, tab: "diff" });
    try {
      const diff = await api.diffOpen(path);
      set({ diff });
      const s = diff.summary;
      get().toast(`Diff: ${s.changed} modificadas · ${s.added} nuevas · ${s.removed} eliminadas · ${(s.similarity * 100).toFixed(1)}% igual`);
    } catch (e) {
      get().toast(errText(e), true);
    } finally {
      set({ diffBusy: false });
    }
  },
  async closeDiff() {
    await api.diffClose().catch(() => {});
    set({ diff: null, tab: "disasm" });
  },
  graphMode: "cfg",
  cg: { center: null, up: 1, down: 2, imports: false, class: null, path_to: null, max: 150 },
  setGraphMode: (graphMode) => set({ graphMode, tab: "graph" }),
  setCg: (r) => set({ cg: { ...get().cg, ...r }, graphMode: "calls", tab: "graph" }),
  consoleOpen: false,
  con: [],
  pyRunning: false,
  py: null,

  toggleConsole(open) {
    const next = open ?? !get().consoleOpen;
    set({ consoleOpen: next });
    if (next && !get().py) {
      api
        .pyInfo()
        .then((py) => {
          set({ py });
          get().conAppend({ kind: "info", text: `Python ${py.version} · ${py.python}\nMódulos: reva, idc, idautils, idaapi (e ida_*). help() en reva.help(). Enter ejecuta · Shift+Enter nueva línea · ↑↓ historial` });
        })
        .catch((e) => get().conAppend({ kind: "err", text: errText(e) }));
    }
  },

  conAppend(l) {
    const con = get().con;
    const last = con[con.length - 1];
    // Une trozos consecutivos del mismo tipo (la salida llega en bloques).
    if (last && last.kind === l.kind && (l.kind === "out" || l.kind === "err")) {
      const merged = [...con.slice(0, -1), { kind: l.kind, text: last.text + l.text }];
      set({ con: trimCon(merged) });
    } else set({ con: trimCon([...con, l]) });
  },

  conClear: () => set({ con: [] }),

  pyJump(addr) {
    if (get().pyRunning) pendingJump = addr;
    else void get().goTo(addr);
  },

  async pyRun(what) {
    if (get().pyRunning) return;
    set({ pyRunning: true });
    if (!get().consoleOpen) get().toggleConsole(true);
    const here = get().selected;
    const t0 = performance.now();
    try {
      let r: PyResult;
      if ("code" in what) {
        get().conAppend({ kind: "in", text: what.code });
        r = await api.pyExec(what.code, here);
      } else {
        get().conAppend({ kind: "info", text: `▶ ${what.file}` });
        r = await api.pyRunFile(what.file, here);
      }
      if (!get().py) api.pyInfo().then((py) => set({ py })).catch(() => {});
      if (r.error) get().conAppend({ kind: "err", text: r.error });
      if ("file" in what) get().conAppend({ kind: "info", text: `${r.ok ? "✓" : "✗"} ${(performance.now() - t0).toFixed(0)} ms · ${r.calls} llamadas al motor` });
      if (r.mutated) await get().refresh();
    } catch (e) {
      get().conAppend({ kind: "err", text: errText(e) });
      set({ py: null });
    } finally {
      set({ pyRunning: false });
      const j = pendingJump;
      pendingJump = null;
      if (j) await get().goTo(j);
    }
  },

  async analyzeAll() {
    if (get().auditRunning || !get().meta) return;
    set({ tab: "audit", auditRunning: true, audit: null, auditLive: [], auditStages: STAGE_TITLES.map(() => ({ status: "pending" })) });
    const un = await listen<AuditEvent>("audit://event", ({ payload: e }) => {
      if (e.type === "finding") {
        set({ auditLive: [...get().auditLive, e.finding] });
        return;
      }
      const st = [...get().auditStages];
      st[e.number - 1] = e.type === "started" ? { status: "running" } : { status: "done", ms: e.elapsed_ms, findings: e.findings };
      set({ auditStages: st });
    });
    const t0 = performance.now();
    try {
      const audit = await api.analyzeAll();
      set({
        audit,
        auditStages: audit.stages.map((s) => ({ status: "done", ms: s.elapsed_ms, findings: s.findings.length })),
      });
      get().toast(`ANALIZAR TODO: ${audit.stages.reduce((n, s) => n + s.findings.length, 0)} hallazgos · dificultad ${audit.score.value.toFixed(1)}/10 · ${(performance.now() - t0).toFixed(0)} ms`);
    } catch (e) {
      get().toast(errText(e), true);
    } finally {
      un();
      set({ auditRunning: false });
    }
  },

  async open(path) {
    set({ loading: `Analizando ${path.split(/[\\/]/).pop()}…` });
    try {
      const meta = await api.openBinary(path);
      const tree = await api.tree();
      set({
        meta, tree, view: null, selected: null, inspect: null, history: [], future: [], tab: "disasm", rev: get().rev + 1,
        audit: null, auditLive: [], auditStages: STAGE_TITLES.map(() => ({ status: "pending" })),
        py: null,
        diff: null,
        cg: { ...get().cg, center: null, class: null, path_to: null },
      });
      if (get().consoleOpen) get().toggleConsole(true);
      const first = meta.entry ?? (await api.functions("", 0, 1)).items[0]?.start;
      if (first) await get().goTo(first, { noHistory: true });
      get().toast(`${meta.file}: ${meta.functions} funciones · ${meta.classes} clases · ${meta.loadMs.toFixed(0)} ms`);
    } catch (e) {
      get().toast(errText(e), true);
    } finally {
      set({ loading: null });
    }
  },

  async goTo(addr, opts) {
    try {
      const cur = get().view;
      const inCurrent = cur && BigInt(addr) >= BigInt(cur.start) && BigInt(addr) < BigInt(cur.end);
      let view = cur;
      if (!inCurrent) {
        try {
          view = await api.functionView(addr);
        } catch {
          // No es código: solo inspector.
          view = cur;
        }
      }
      const prev = get().selected;
      set({
        view,
        // En modo grafo CFG se sigue en el grafo (como IDA).
        tab: get().tab === "graph" && get().graphMode === "cfg" ? "graph" : get().tab === "pseudo" ? "pseudo" : "disasm",
        history: opts?.noHistory || !prev || prev === addr ? get().history : [...get().history, prev].slice(-200),
        future: opts?.noHistory ? get().future : [],
      });
      await get().select(addr);
    } catch (e) {
      get().toast(errText(e), true);
    }
  },

  async select(addr) {
    set({ selected: addr });
    try {
      set({ inspect: await api.inspect(addr) });
    } catch (e) {
      set({ inspect: null });
      get().toast(errText(e), true);
    }
  },

  back() {
    const h = get().history;
    const last = h[h.length - 1];
    if (!last) return;
    const cur = get().selected;
    set({ history: h.slice(0, -1), future: cur ? [cur, ...get().future] : get().future });
    void get().goTo(last, { noHistory: true });
  },

  forward() {
    const [next, ...rest] = get().future;
    if (!next) return;
    const cur = get().selected;
    set({ future: rest, history: cur ? [...get().history, cur] : get().history });
    void get().goTo(next, { noHistory: true });
  },

  setTab: (tab) => set({ tab }),
  setDialog: (dialog) => set({ dialog }),

  toast(text, error) {
    const id = ++toastId;
    set({ toasts: [...get().toasts, { id, text, error }] });
    setTimeout(() => set({ toasts: get().toasts.filter((t) => t.id !== id) }), error ? 6000 : 3500);
  },

  async refresh() {
    const v = get().view;
    const tree = await api.tree();
    set({ tree, rev: get().rev + 1 });
    if (v) set({ view: await api.functionView(v.start) });
    const s = get().selected;
    if (s) await get().select(s);
  },
}));
