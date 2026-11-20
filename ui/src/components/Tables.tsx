// Pestañas centrales tabulares: funciones, strings, métodos ObjC e info.
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, FnRow, StrRow, SwiftInfo } from "../ipc";
import { useStore } from "../store";
import { useT } from "../i18n";

function useDebounced<T>(v: T, ms = 150) {
  const [d, setD] = useState(v);
  useEffect(() => {
    const t = setTimeout(() => setD(v), ms);
    return () => clearTimeout(t);
  }, [v, ms]);
  return d;
}

function VTable<T>({ rows, height = 22, header, render, onClick, onDouble }: {
  rows: T[]; height?: number; header: React.ReactNode; render: (r: T) => React.ReactNode;
  onClick?: (r: T) => void; onDouble?: (r: T) => void;
}) {
  const parent = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: rows.length, getScrollElement: () => parent.current, estimateSize: () => height, overscan: 20 });
  return (
    <div className="flex-1 flex flex-col min-h-0">
      <div className="flex px-3 py-1.5 text-[11px] uppercase tracking-wider text-mut border-b border-line bg-panel shrink-0">{header}</div>
      <div ref={parent} className="flex-1 overflow-auto">
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((vi) => {
            const r = rows[vi.index];
            return (
              <div
                key={vi.key}
                style={{ position: "absolute", top: 0, left: 0, right: 0, height, transform: `translateY(${vi.start}px)` }}
                className="flex items-center px-3 hover:bg-panel2 cursor-default text-[12.5px]"
                onClick={() => onClick?.(r)}
                onDoubleClick={() => onDouble?.(r)}
              >
                {render(r)}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

export function StringsTab() {
  const t = useT();
  const tree = useStore((s) => s.tree);
  const select = useStore((s) => s.select);
  const goTo = useStore((s) => s.goTo);
  const [filter, setFilter] = useState("");
  const [cat, setCat] = useState("all");
  const [data, setData] = useState<{ total: number; items: StrRow[] }>({ total: 0, items: [] });
  const q = useDebounced(filter);
  useEffect(() => {
    void api.strings(q, cat, 0, 50_000).then(setData);
  }, [q, cat]);
  const cats = [["all", t("tables.all")], ...(tree?.stringCategories.map(([c, n]) => [c, `${c} (${n})`]) ?? [])];
  return (
    <div className="flex-1 flex flex-col min-h-0" data-testid="strings-tab">
      <div className="flex gap-2 p-2 border-b border-line shrink-0 items-center">
        <input value={filter} onChange={(e) => setFilter(e.target.value)} placeholder={t("tables.searchStrings")} className="input flex-1" />
        <select value={cat} onChange={(e) => setCat(e.target.value)} className="input">
          {cats.map(([v, l]) => (
            <option key={v} value={v}>
              {l}
            </option>
          ))}
        </select>
        <span className="text-mut text-xs">{data.total} strings</span>
      </div>
      <VTable
        rows={data.items}
        header={
          <>
            <span className="w-[120px]">{t("tables.address")}</span>
            <span className="w-[90px]">{t("tables.category")}</span>
            <span className="flex-1">{t("tables.value")}</span>
            <span className="w-[60px] text-right">Xrefs</span>
            <span className="w-[280px] pl-4">{t("tables.firstUse")}</span>
          </>
        }
        render={(r) => (
          <>
            <span className="w-[120px] mono text-mut">{r.address}</span>
            <span className={`w-[90px] text-[11.5px] ${catColor(r.category)}`}>{r.category}</span>
            <span className="flex-1 mono text-str truncate selectable" title={r.value}>
              {r.kind === "cfstring" ? "@" : ""}"{r.value.replace(/\n/g, "⏎")}"
            </span>
            <span className="w-[60px] text-right mono">{r.xrefs}</span>
            <span className="w-[280px] pl-4 mono text-acc truncate" onClick={(e) => { e.stopPropagation(); if (r.firstUseAddr) void goTo(r.firstUseAddr); }}>
              {r.firstUse ?? ""}
            </span>
          </>
        )}
        onClick={(r) => void select(r.address)}
        onDouble={(r) => r.firstUseAddr && void goTo(r.firstUseAddr)}
      />
    </div>
  );
}

function catColor(c: string) {
  return (
    { url: "text-acc", domain: "text-acc", path: "text-cm", format: "text-mn", base64: "text-warn", high_entropy: "text-warn", highentropy: "text-warn", error: "text-[#ff7b7b]" } as Record<string, string>
  )[c] ?? "text-mut";
}

export function FunctionsTab() {
  const t = useT();
  const goTo = useStore((s) => s.goTo);
  const rev = useStore((s) => s.rev);
  const [filter, setFilter] = useState("");
  const [rows, setRows] = useState<FnRow[]>([]);
  const [total, setTotal] = useState(0);
  const q = useDebounced(filter);
  useEffect(() => {
    void api.functions(q, 0, 100_000).then((p) => {
      setRows(p.items);
      setTotal(p.total);
    });
  }, [q, rev]);
  return (
    <div className="flex-1 flex flex-col min-h-0">
      <div className="flex gap-2 p-2 border-b border-line shrink-0 items-center">
        <input value={filter} onChange={(e) => setFilter(e.target.value)} placeholder={t("tables.filterFunctions")} className="input flex-1" />
        <span className="text-mut text-xs">{t("tables.functionsCount", { n: total })}{total > rows.length ? ` (${t("tables.showing", { n: rows.length })})` : ""}</span>
      </div>
      <VTable
        rows={rows}
        header={
          <>
            <span className="w-[130px]">{t("tables.start")}</span>
            <span className="w-[80px] text-right pr-4">{t("tables.size")}</span>
            <span className="w-[80px] text-right pr-4">{t("tables.callers")}</span>
            <span className="w-[110px]">{t("tables.source")}</span>
            <span className="flex-1">{t("tables.name")}</span>
          </>
        }
        render={(r) => (
          <>
            <span className="w-[130px] mono text-mut">{r.start}</span>
            <span className="w-[80px] text-right pr-4 mono">{r.size}</span>
            <span className="w-[80px] text-right pr-4 mono">{r.callers}</span>
            <span className="w-[110px] text-mut text-[11.5px]">{r.source}</span>
            <span className="flex-1 mono truncate" title={r.demangled ? r.name : undefined}>
              {r.demangled ?? r.name}
              {r.flags.map((f) => (
                <span key={f} className="ml-2 text-[11px] text-warn">
                  {f}
                </span>
              ))}
            </span>
          </>
        )}
        onDouble={(r) => void goTo(r.start)}
        onClick={(r) => void goTo(r.start)}
      />
    </div>
  );
}

export function ClassesTab() {
  const t = useT();
  const tree = useStore((s) => s.tree);
  const goTo = useStore((s) => s.goTo);
  const rev = useStore((s) => s.rev);
  const [filter, setFilter] = useState("");
  const [swift, setSwift] = useState<SwiftInfo | null>(null);
  const [mode, setMode] = useState<"objc" | "swift">("objc");
  useEffect(() => {
    void api.swift().then((sw) => {
      setSwift(sw);
      if (sw.types.length && !(tree?.classes?.length)) setMode("swift");
    }).catch(() => setSwift(null));
  }, [rev, tree]);
  const rows = useMemo(() => {
    const q = filter.toLowerCase();
    const out: { cls: string; kind: string; name: string; imp?: string; sup?: string }[] = [];
    for (const c of tree?.classes ?? []) for (const m of c.methods) out.push({ cls: c.name, kind: m.kind, name: m.name, imp: m.imp, sup: c.superclass });
    return out.filter((r) => !q || `${r.kind}[${r.cls} ${r.name}]`.toLowerCase().includes(q));
  }, [tree, filter]);
  const swiftTypes = useMemo(() => {
    const q = filter.toLowerCase();
    return (swift?.types ?? []).filter((t) => !q || t.declaration.toLowerCase().includes(q));
  }, [swift, filter]);
  const nSwift = swift?.types.length ?? 0;
  return (
    <div className="flex-1 flex flex-col min-h-0">
      <div className="flex gap-2 p-2 border-b border-line shrink-0 items-center">
        <div className="flex rounded border border-line overflow-hidden text-xs shrink-0">
          <button className={`px-2 py-1 ${mode === "objc" ? "bg-acc/20 text-acc" : "text-mut"}`} onClick={() => setMode("objc")}>
            Objective-C
          </button>
          <button className={`px-2 py-1 ${mode === "swift" ? "bg-acc/20 text-acc" : "text-mut"}`} onClick={() => setMode("swift")}>
            Swift ({nSwift})
          </button>
        </div>
        <input
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          placeholder={mode === "objc" ? t("tables.filterMethods") : t("tables.filterTypes")}
          className="input flex-1"
        />
        <span className="text-mut text-xs">{mode === "objc" ? t("tables.methods", { n: rows.length }) : t("tables.types", { n: swiftTypes.length })}</span>
      </div>
      {mode === "objc" ? (
        <VTable
          rows={rows}
          header={
            <>
              <span className="w-[260px]">{t("tables.class")}</span>
              <span className="flex-1">{t("tables.method")}</span>
              <span className="w-[140px]">IMP</span>
            </>
          }
          render={(r) => (
            <>
              <span className="w-[260px] truncate">{r.cls}</span>
              <span className="flex-1 mono truncate">
                <span className="text-mut">{r.kind} </span>
                {r.name}
              </span>
              <span className="w-[140px] mono text-acc">{r.imp ?? "—"}</span>
            </>
          )}
          onClick={(r) => r.imp && void goTo(r.imp)}
        />
      ) : (
        <div className="flex-1 overflow-auto p-3 space-y-3">
          {nSwift === 0 && <div className="text-mut text-sm">{t("tables.noSwift")}</div>}
          {swiftTypes.map((t) => (
            <div key={t.address} className="border border-line rounded p-2 bg-panel/40">
              <div className="flex items-center gap-2 text-xs mb-1">
                <span className="text-warn">{t.kind}</span>
                <span className="mono font-semibold">{t.fullName}</span>
                <button className="mono text-acc hover:underline" onClick={() => void goTo(t.address)}>{t.address}</button>
                {t.accessFunction && (
                  <button className="text-mut hover:text-acc" onClick={() => void goTo(t.accessFunction!)}>
                    accessor {t.accessFunction}
                  </button>
                )}
              </div>
              <pre className="mono text-[12px] whitespace-pre-wrap leading-5">{t.declaration}</pre>
              {t.methods.length > 0 && (
                <div className="mt-1 flex flex-wrap gap-x-3 text-[12px]">
                  {t.methods.map((m) => (
                    <button key={m.imp} className="mono text-acc hover:underline" onClick={() => void goTo(m.imp)} title={m.imp}>
                      {m.name}
                    </button>
                  ))}
                </div>
              )}
            </div>
          ))}
          {(swift?.protocols.length ?? 0) > 0 && mode === "swift" && (
            <div className="text-[12px] mono text-mut">
              {swift!.protocols.map(([a, n]) => (
                <div key={a}>
                  protocol <button className="text-acc hover:underline" onClick={() => void goTo(a)}>{n}</button>
                </div>
              ))}
              {swift!.conformances.map(([t, p], i) => (
                <div key={i}>extension {t}: {p}</div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export function InfoTab() {
  const t = useT();
  const m = useStore((s) => s.meta);
  if (!m) return null;
  const rows: [string, string | number | undefined][] = [
    [t("info.file"), m.path],
    [t("info.arch"), `${m.arch}${m.archs.length > 1 ? `  (fat: ${m.archs.join(", ")})` : ""}`],
    [t("info.type"), m.fileType],
    [t("info.platform"), m.platform],
    ["Install name", m.installName],
    ["UUID", m.uuid],
    ["Entry point", m.entry],
    [t("info.encryption"), m.encrypted ? t("info.encrypted") : "no"],
    ["Fixups", m.fixups],
    [t("info.functions"), m.functions],
    [t("info.classesMethods"), `${m.classes} / ${m.methods}`],
    ["Strings", m.strings],
    ["Imports (stubs)", m.stubs],
    ["objc_msgSend", t("info.msgsend", { n: m.msgsends, r: m.msgsendsResolved })],
    [t("info.coverage"), t("info.holes", { p: m.coverage.toFixed(1), n: m.holes })],
    [t("info.loadTime"), `${m.loadMs.toFixed(0)} ms`],
  ];
  return (
    <div className="flex-1 overflow-auto p-5 text-[13px]">
      <table className="w-full max-w-[900px]">
        <tbody>
          {rows.filter(([, v]) => v !== undefined && v !== null && v !== "").map(([k, v]) => (
            <tr key={k} className="border-b border-line">
              <td className="py-1.5 pr-6 text-mut w-[180px]">{k}</td>
              <td className={`py-1.5 mono selectable ${k === "Cifrado" && m.encrypted ? "text-warn" : ""}`}>{v}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <h3 className="mt-6 mb-2 text-mut uppercase text-[11px] tracking-wider">{t("info.timings")}</h3>
      <div className="flex gap-2 flex-wrap">
        {m.timings.map(([n, t]) => (
          <span key={n} className="px-2 py-1 rounded bg-panel2 mono text-[12px]">
            {n} {t.toFixed(0)} ms
          </span>
        ))}
      </div>
      <h3 className="mt-6 mb-2 text-mut uppercase text-[11px] tracking-wider">{t("info.diagnostics", { n: m.diagnostics.length })}</h3>
      {m.diagnostics.length === 0 ? <div className="text-cm">{t("info.noIssues")}</div> : m.diagnostics.map((d, i) => <div key={i} className="mono text-[12px] text-warn">{d}</div>)}
    </div>
  );
}
