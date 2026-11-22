// Llamadas tipadas al backend (comandos Tauri). Las direcciones son strings hex.
import { invoke as rawInvoke } from "@tauri-apps/api/core";
import { currentLang } from "./i18n";

// Cada llamada IPC lleva el idioma de la UI: se sincroniza con el backend
// (set_lang) antes de la primera llamada y cada vez que cambia, y además va
// en la cabecera `x-reva-lang`.
let syncedLang: string | null = null;
export async function syncLang(force = false): Promise<void> {
  const l = currentLang();
  if (!inTauri() || (!force && syncedLang === l)) return;
  syncedLang = l;
  await rawInvoke("set_lang", { lang: l });
}
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  await syncLang();
  return rawInvoke<T>(cmd, args, { headers: { "x-reva-lang": currentLang() } });
}

export interface Meta {
  file: string; path: string; arch: string; archs: string[]; fileType: string;
  uuid?: string; platform?: string; installName?: string; encrypted: boolean; entry?: string;
  functions: number; strings: number; classes: number; methods: number; stubs: number;
  msgsends: number; msgsendsResolved: number; coverage: number; holes: number; loadMs: number;
  fixups: string; timings: [string, number][]; diagnostics: string[];
}
export interface Section { name: string; addr: string; size: number; kind: string }
export interface SegmentT { name: string; vmaddr: string; vmsize: number; prot: string; sections: Section[] }
export interface Method { kind: string; name: string; imp?: string }
export interface ClassT {
  name: string; address: string; superclass?: string; externalSuper: boolean; isCategory: boolean;
  protocols: string[]; ivars: string[]; methods: Method[];
}
export interface Tree { segments: SegmentT[]; classes: ClassT[]; imports: [string, string][]; stringCategories: [string, number][] }
export interface Page<T> { total: number; items: T[] }
export interface FnRow { start: string; size: number; name: string; demangled?: string; source: string; callers: number; flags: string[] }
export interface PseudoLine { text: string; addr?: string }
export interface Pseudo { function: string; name: string; signature: string; lines: PseudoLine[]; warnings: string[]; ms: number }
export interface SwiftMethod { imp: string; kind: string; name: string }
export interface SwiftType {
  address: string; kind: string; fullName: string; declaration: string; accessFunction?: string;
  fields: number; methods: SwiftMethod[]; conformances: string[];
}
export interface SwiftInfo { types: SwiftType[]; protocols: [string, string][]; conformances: [string, string, string | null][] }
export interface Line {
  addr: string; bytes: string; label?: string; mnemonic: string; operands: string;
  comment?: string; userComment?: string; target?: string; targetIsFunction: boolean;
}
export interface Xref { from: string; to: string; kind: string; desc: string }
export interface Callee { address: string; name: string; external: boolean }
export interface FnView {
  start: string; end: string; name: string; objcMethod?: string; size: number; insns: number; blocks: number;
  source: string; flags: string[]; callers: Xref[]; callees: Callee[]; lines: Line[];
}
export interface StrRow {
  address: string; value: string; category: string; kind: string; section: string;
  xrefs: number; firstUse?: string; firstUseAddr?: string;
}
export interface Xrefs { address: string; name: string; to: Xref[]; from: Xref[] }
export interface Inspect {
  address: string; name?: string; kind: string; segment?: string; section?: string; function?: string;
  functionStart?: string; offset?: number; string?: string; stringCategory?: string; msgsend?: string;
  ivar?: string; bytes?: string; comment?: string; xrefsTo: Xref[]; xrefsToTotal: number; xrefsFrom: Xref[];
}
export interface Hit { kind: string; address: string; label: string; detail: string }
export interface ExportRequest { kind: string; value: string; depth: number; format: string; path: string }
export interface ExportResult { path: string; functions: number; bytes: number }

// ANALIZAR TODO
export type Severity = "info" | "low" | "medium" | "high";
export type Confidence = "low" | "medium" | "high";
export interface Evidence { address?: string; text: string }
export interface Finding {
  stage: string; id: string; severity: Severity; confidence: Confidence; title: string; detail: string;
  address?: string; evidence: Evidence[]; undo?: string;
}
export interface Cell { text: string; address?: string }
export interface AuditTable { title: string; columns: string[]; rows: Cell[][] }
export interface StageResult {
  stage: string; number: number; title: string; elapsed_ms: number; facts: [string, string][];
  findings: Finding[]; tables: AuditTable[];
}
export interface AuditReport {
  tool: string; file: string; arch: string; file_type: string; summary: string[];
  score: { value: number; reasons: [string, number][] }; stages: StageResult[]; total_ms: number;
}
export type AuditEvent =
  | { type: "started"; stage: string; number: number; title: string }
  | { type: "finished"; stage: string; number: number; elapsed_ms: number; findings: number }
  | { type: "finding"; finding: Finding };

// Grafos
export interface Metrics { charW: number; lineH: number }
export interface GBlock {
  id: number; start: string; end: string; x: number; y: number; w: number; h: number;
  label: string; kind: string; entry: boolean; exit: boolean; lines: Line[];
}
export interface GEdge { from: number; to: number; kind: "true" | "false" | "jump" | "fall" | "switch"; back: boolean; points: [number, number][] }
export interface CfgView { name: string; start: string; end: string; blocks: GBlock[]; edges: GEdge[]; width: number; height: number; crossings: number; ms: number }
export interface CgNode {
  id: number; addr: string; label: string; kind: "func" | "import"; role: "center" | "path" | "class" | "other";
  x: number; y: number; w: number; h: number; callers: number; callees: number; hidden_callers: number; hidden_callees: number;
}
export interface CgEdge { from: number; to: number; back: boolean; on_path: boolean; points: [number, number][] }
export interface CallGraph { title: string; nodes: CgNode[]; edges: CgEdge[]; width: number; height: number; truncated: boolean; path: string[]; ms: number }
export interface CgRequest { center?: string | null; up: number; down: number; imports: boolean; class?: string | null; path_to?: string | null; max: number }

// Emulación
export interface EmuResult {
  ok: boolean; stop: string; x0: string; x0_dec: number; x0_string?: string; steps: number;
  registers: [string, string][]; args: string[];
  writes: { addr: string; len: number; hex: string; text?: string; region: string }[];
  strings: [string, string][];
  calls: { at: string; name: string; x0: string; x1: string; x2: string; ret: string; emulated: boolean }[];
  trace: string[]; ms: number;
}

// Notas
export interface Mark { addr: string; text: string; place: string }
export interface Marks { comments: Mark[]; names: Mark[]; db?: string; db_error?: string; sha256: string }

// Diff
export interface DFunc { addr: string; name: string; size: number; insns: number; blocks: number }
export interface DPair { a: DFunc; b: DFunc; how: string; similarity: number; changed: boolean }
export interface DStr { value: string; addr: string; category: string }
export interface DClass { class: string; status: "added" | "removed" | "changed"; methods_added: string[]; methods_removed: string[]; ivars_added: string[]; ivars_removed: string[] }
export interface DSecret { status: "added" | "removed"; kind: string; title: string; evidence: string }
export interface DiffResult {
  file_a: string; file_b: string; ms: number;
  summary: {
    functions_a: number; functions_b: number; identical: number; changed: number; added: number; removed: number;
    strings_added: number; strings_removed: number; classes_added: number; classes_removed: number; classes_changed: number;
    secrets_changed: number; similarity: number; by_method: Record<string, number>;
  };
  changed: DPair[]; identical: DPair[]; added: DFunc[]; removed: DFunc[];
  strings_added: DStr[]; strings_removed: DStr[]; classes: DClass[]; secrets: DSecret[];
}
export interface SideLine { addr: string; text: string }
export interface SideBySide { name_a: string; name_b: string; similarity: number; rows: { status: "same" | "changed" | "added" | "removed"; a?: SideLine; b?: SideLine }[] }

// Consola Python
export interface PyInfo { python: string; version: string }
export interface PyResult { ok: boolean; error?: string; mutated: boolean; calls: number; ms: number }
export interface PyOut { text: string; err: boolean }

export const inTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export const api = {
  openBinary: (path: string, arch?: string) => invoke<Meta>("open_binary", { path, arch: arch ?? null }),
  initialFile: () => invoke<string | null>("initial_file"),
  initialDiff: () => invoke<string | null>("initial_diff"),
  emulate: (addr: string, args: string[], callSite: boolean, maxSteps?: number) => invoke<EmuResult>("emulate", { addr, args, callSite, maxSteps }),
  getNotes: () => invoke<string>("get_notes"),
  setNotes: (text: string) => invoke<void>("set_notes", { text }),
  userMarks: () => invoke<Marks>("user_marks"),
  meta: () => invoke<Meta>("get_meta"),
  tree: () => invoke<Tree>("get_tree"),
  functions: (filter: string, offset: number, limit: number) => invoke<Page<FnRow>>("list_functions", { filter, offset, limit }),
  swift: () => invoke<SwiftInfo>("get_swift"),
  decompile: (addr: string) => invoke<Pseudo>("decompile", { addr }),
  functionView: (addr: string) => invoke<FnView>("function_view", { addr }),
  linearView: (addr: string, count: number) => invoke<Line[]>("linear_view", { addr, count }),
  strings: (filter: string, category: string, offset: number, limit: number) =>
    invoke<Page<StrRow>>("list_strings", { filter, category, offset, limit }),
  xrefs: (addr: string) => invoke<Xrefs>("get_xrefs", { addr }),
  inspect: (addr: string) => invoke<Inspect>("inspect", { addr }),
  search: (query: string, limit = 80) => invoke<Hit[]>("search", { query, limit }),
  resolve: (query: string) => invoke<string>("resolve", { query }),
  rename: (addr: string, name: string) => invoke<void>("rename", { addr, name }),
  setComment: (addr: string, text: string) => invoke<void>("set_comment", { addr, text }),
  exportAnalysis: (request: ExportRequest) => invoke<ExportResult>("export_analysis", { request }),
  analyzeAll: () => invoke<AuditReport>("analyze_all"),
  getAudit: () => invoke<AuditReport | null>("get_audit"),
  exportAudit: (format: string, path: string) => invoke<string>("export_audit", { format, path }),
  getCfg: (addr: string, m: Metrics) => invoke<CfgView>("get_cfg", { addr, metrics: { char_w: m.charW, line_h: m.lineH } }),
  getCallgraph: (r: CgRequest, m: Metrics) => invoke<CallGraph>("get_callgraph", { request: { ...r, metrics: { char_w: m.charW, line_h: m.lineH } } }),
  diffOpen: (path: string) => invoke<DiffResult>("diff_open", { path }),
  diffGet: () => invoke<DiffResult | null>("diff_get"),
  diffClose: () => invoke<void>("diff_close"),
  diffFunction: (a: string | null, b: string | null) => invoke<SideBySide>("diff_function", { a, b }),
  diffExport: (format: string, path: string) => invoke<string>("diff_export", { format, path }),
  pyInfo: () => invoke<PyInfo>("py_info"),
  pyExec: (code: string, here: string | null) => invoke<PyResult>("py_exec", { code, here }),
  pyRunFile: (path: string, here: string | null) => invoke<PyResult>("py_run_file", { path, here }),
  pyStop: () => invoke<void>("py_stop"),
};

export const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));

// Laboratorio: las herramientas del servidor MCP desde la app.
export interface LabProp { type?: string; description?: string; enum?: string[]; default?: unknown }
export interface LabTool { name: string; description?: string; inputSchema?: { properties?: Record<string, LabProp>; required?: string[] } }
export const labTools = () => invoke<{ tools: LabTool[]; workflows: unknown[] }>("lab_tools");
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export const labCall = (name: string, args: Record<string, unknown>) => invoke<Record<string, any>>("lab_call", { name, args });
