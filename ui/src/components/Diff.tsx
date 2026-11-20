// Pestaña "Diff": comparación con otra versión del binario.
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, DFunc, DPair, errText, SideBySide } from "../ipc";
import { useStore } from "../store";
import { tNow, type Key } from "../i18n";
import { useT } from "../i18n";

type Sub = "changed" | "added" | "removed" | "identical" | "strings" | "classes" | "secrets";
type Sel = { a: string | null; b: string | null; key: string } | null;

const HOW = (k: string) => (["name", "hash", "callgraph", "signature", "similar"].includes(k) ? tNow(`diff.how.${k}` as Key) : k);

export function DiffTab() {
  const t = useT();
  const d = useStore((s) => s.diff);
  const busy = useStore((s) => s.diffBusy);
  const goTo = useStore((s) => s.goTo);
  const toast = useStore((s) => s.toast);
  const closeDiff = useStore((s) => s.closeDiff);
  const [sub, setSub] = useState<Sub>("changed");
  const [sel, setSel] = useState<Sel>(null);
  const [filter, setFilter] = useState("");
  const [sbs, setSbs] = useState<SideBySide | null>(null);

  useEffect(() => {
    if (!sel) return setSbs(null);
    let live = true;
    api
      .diffFunction(sel.a, sel.b)
      .then((r) => live && setSbs(r))
      .catch((e) => toast(errText(e), true));
    return () => {
      live = false;
    };
  }, [sel?.key]); // eslint-disable-line react-hooks/exhaustive-deps

  if (busy) return <div className="flex-1 grid place-items-center text-mut">{t("diff.busy")}</div>;
  if (!d) return <div className="flex-1 grid place-items-center text-mut">{t("diff.empty")}</div>;
  const s = d.summary;
  const f = filter.toLowerCase();
  const exportAs = async (fmt: string, label: string) => {
    const path = await saveDialog({ title: t("diff.saveTitle", { f: label }), defaultPath: `diff_${d.file_a}_${d.file_b}.${fmt}`, filters: [{ name: label, extensions: [fmt] }] });
    if (!path) return;
    try {
      toast(t("diff.saved", { p: await api.diffExport(fmt, path) }));
    } catch (e) {
      toast(errText(e), true);
    }
  };
  const subs: [Sub, string, number][] = [
    ["changed", t("diff.changed"), s.changed],
    ["added", t("diff.added"), s.added],
    ["removed", t("diff.removed"), s.removed],
    ["identical", t("diff.identical"), s.identical],
    ["strings", "Strings", s.strings_added + s.strings_removed],
    ["classes", t("diff.classes"), d.classes.length],
    ["secrets", t("diff.secrets"), s.secrets_changed],
  ];
  return (
    <div className="flex-1 flex flex-col min-h-0" data-testid="diff-tab">
      <div className="px-4 py-2 border-b border-line bg-panel shrink-0">
        <div className="flex items-center gap-3">
          <span className="mono text-[13px]">
            <span className="text-[#ff9b9b]">{d.file_a}</span> <span className="text-mut">→</span> <span className="text-[#8be0a4]">{d.file_b}</span>
          </span>
          <span className="text-mut text-[12px]">{d.ms.toFixed(0)} ms · {t("diff.matchedBy")} {Object.entries(s.by_method).map(([k, v]) => `${HOW(k)} ${v}`).join(", ")}</span>
          <div className="ml-auto flex gap-1.5">
            <button className="btn" onClick={() => void exportAs("html", "HTML")}>HTML</button>
            <button className="btn" onClick={() => void exportAs("md", "Markdown")}>MD</button>
            <button className="btn" onClick={() => void exportAs("json", "JSON")}>JSON</button>
            <button className="btn" onClick={() => void closeDiff()} title={t("diff.closeTitle")}>{t("common.close")}</button>
          </div>
        </div>
        <div className="flex gap-2 mt-2 flex-wrap">
          <Card label={t("diff.similarity")} value={`${(s.similarity * 100).toFixed(1)}%`} color="#5aa2ff" />
          <Card label={t("diff.functions")} value={`${s.functions_a} → ${s.functions_b}`} />
          <Card label={t("diff.cardChanged")} value={s.changed} color="#f0c060" />
          <Card label={t("diff.cardAdded")} value={s.added} color="#8be0a4" />
          <Card label={t("diff.cardRemoved")} value={s.removed} color="#ff9b9b" />
          <Card label="Strings" value={`+${s.strings_added} −${s.strings_removed}`} />
          <Card label={t("diff.cardClasses")} value={`+${s.classes_added} −${s.classes_removed} ~${s.classes_changed}`} />
          <Card label={t("diff.keys")} value={s.secrets_changed} color={s.secrets_changed ? "#ff9b9b" : undefined} />
        </div>
      </div>
      <div className="flex items-center gap-1 px-3 py-1.5 border-b border-line text-[12.5px] shrink-0 whitespace-nowrap overflow-x-auto">
        {subs.map(([k, t, n]) => (
          <button key={k} className={`px-2.5 py-1 rounded ${sub === k ? "bg-[#1c2740] text-white" : "text-mut hover:text-fg"}`} onClick={() => setSub(k)}>
            {t} <span className="text-[11px] opacity-70">{n}</span>
          </button>
        ))}
        <input className="input !py-0.5 ml-auto w-[220px]" placeholder={t("diff.filter")} value={filter} onChange={(e) => setFilter(e.target.value)} />
      </div>
      <div className="flex-1 flex min-h-0">
        <div className={`${sel ? "w-[44%]" : "flex-1"} min-w-0 overflow-auto border-r border-line`}>
          {(sub === "changed" || sub === "identical") && (
            <PairTable pairs={(sub === "changed" ? d.changed : d.identical).filter((p) => !f || p.a.name.toLowerCase().includes(f) || p.b.name.toLowerCase().includes(f))} sel={sel} onPick={(p) => setSel({ a: p.a.addr, b: p.b.addr, key: p.a.addr + p.b.addr })} onGo={(p) => void goTo(p.a.addr)} />
          )}
          {(sub === "added" || sub === "removed") && (
            <FuncTable
              funcs={(sub === "added" ? d.added : d.removed).filter((x) => !f || x.name.toLowerCase().includes(f))}
              kind={sub}
              sel={sel}
              onPick={(x) => setSel(sub === "added" ? { a: null, b: x.addr, key: "b" + x.addr } : { a: x.addr, b: null, key: "a" + x.addr })}
              onGo={sub === "removed" ? (x) => void goTo(x.addr) : undefined}
            />
          )}
          {sub === "strings" && (
            <table className="w-full text-[12px]">
              <tbody>
                {d.strings_added.filter((x) => !f || x.value.toLowerCase().includes(f)).map((x, i) => (
                  <tr key={"a" + i} className="border-b border-line/50">
                    <td className="px-2 text-[#8be0a4] w-6">+</td>
                    <td className="px-2 mono break-all py-0.5">{x.value}</td>
                    <td className="px-2 text-mut">{x.category}</td>
                  </tr>
                ))}
                {d.strings_removed.filter((x) => !f || x.value.toLowerCase().includes(f)).map((x, i) => (
                  <tr key={"r" + i} className="border-b border-line/50 hover:bg-[#161b26] cursor-pointer" onClick={() => void useStore.getState().select(x.addr)}>
                    <td className="px-2 text-[#ff9b9b] w-6">−</td>
                    <td className="px-2 mono break-all py-0.5">{x.value}</td>
                    <td className="px-2 text-mut">{x.category}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {sub === "classes" && (
            <div className="p-3 space-y-2 text-[12.5px]">
              {d.classes.filter((c) => !f || c.class.toLowerCase().includes(f)).map((c) => (
                <div key={c.class} className="rounded border border-line bg-panel px-3 py-2">
                  <div className="mono">
                    <span className={c.status === "added" ? "text-[#8be0a4]" : c.status === "removed" ? "text-[#ff9b9b]" : "text-[#f0c060]"}>{c.status === "added" ? t("diff.newClass") : c.status === "removed" ? t("diff.removedClass") : t("diff.changedClass")}</span> {c.class}
                  </div>
                  {[...c.methods_added.map((m) => ["+", m]), ...c.ivars_added.map((m) => ["+ ivar", m])].map(([k, m]) => (
                    <div key={k + m} className="mono text-[#8be0a4] pl-4">{k} {m}</div>
                  ))}
                  {[...c.methods_removed.map((m) => ["−", m]), ...c.ivars_removed.map((m) => ["− ivar", m])].map(([k, m]) => (
                    <div key={k + m} className="mono text-[#ff9b9b] pl-4">{k} {m}</div>
                  ))}
                </div>
              ))}
            </div>
          )}
          {sub === "secrets" && (
            <div className="p-3 space-y-2 text-[12.5px]">
              {d.secrets.length === 0 && <div className="text-mut">{t("diff.noSecrets")}</div>}
              {d.secrets.map((x, i) => (
                <div key={i} className="rounded border border-line bg-panel px-3 py-2" style={{ borderLeft: `4px solid ${x.status === "added" ? "#8be0a4" : "#ff9b9b"}` }}>
                  <div>
                    <b>{x.status === "added" ? t("diff.newSecret") : t("diff.removedSecret")}</b> · {x.title}
                  </div>
                  <div className="mono text-[11.5px] text-mut break-all">{x.evidence}</div>
                </div>
              ))}
            </div>
          )}
        </div>
        {sel && <SidePane sbs={sbs} onClose={() => setSel(null)} />}
      </div>
    </div>
  );
}

function Card({ label, value, color }: { label: string; value: string | number; color?: string }) {
  return (
    <div className="rounded-lg border border-line bg-[#12161e] px-3 py-1.5 min-w-[110px]">
      <div className="text-[10.5px] text-mut">{label}</div>
      <div className="text-[16px] font-semibold mono" style={{ color }}>
        {value}
      </div>
    </div>
  );
}

function Bar({ v }: { v: number }) {
  const c = v >= 0.9 ? "#8be0a4" : v >= 0.6 ? "#f0c060" : "#ff9b9b";
  return (
    <div className="flex items-center gap-1.5">
      <div className="w-[60px] h-1.5 rounded bg-line overflow-hidden">
        <div className="h-full" style={{ width: `${v * 100}%`, background: c }} />
      </div>
      <span className="mono text-[11px]" style={{ color: c }}>{(v * 100).toFixed(0)}%</span>
    </div>
  );
}

function PairTable({ pairs, sel, onPick, onGo }: { pairs: DPair[]; sel: Sel; onPick: (p: DPair) => void; onGo: (p: DPair) => void }) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: pairs.length, getScrollElement: () => ref.current, estimateSize: () => 26, overscan: 20 });
  return (
    <div ref={ref} className="h-full overflow-auto text-[12px]">
      <div className="flex px-3 py-1 text-mut border-b border-line sticky top-0 bg-bg z-10">
        <span className="w-[100px]">{t("diff.colSimilarity")}</span>
        <span className="flex-1">{t("diff.colFunction")}</span>
        <span className="w-[110px]">A</span>
        <span className="w-[110px]">B</span>
        <span className="w-[70px]">{t("diff.colBy")}</span>
      </div>
      <div style={{ height: v.getTotalSize(), position: "relative" }}>
        {v.getVirtualItems().map((it) => {
          const p = pairs[it.index];
          const active = sel?.a === p.a.addr && sel?.b === p.b.addr;
          return (
            <div
              key={it.key}
              className={`flex items-center px-3 cursor-pointer ${active ? "bg-[#24324d]" : "hover:bg-[#161b26]"}`}
              style={{ position: "absolute", top: 0, left: 0, right: 0, height: 26, transform: `translateY(${it.start}px)` }}
              onClick={() => onPick(p)}
              onDoubleClick={() => onGo(p)}
              title={t("diff.rowTitle")}
            >
              <span className="w-[100px]">
                <Bar v={p.similarity} />
              </span>
              <span className="flex-1 mono truncate">
                {p.a.name}
                {p.a.name !== p.b.name && <span className="text-mut"> → {p.b.name}</span>}
              </span>
              <span className="w-[110px] mono text-mut">{p.a.addr}</span>
              <span className="w-[110px] mono text-mut">{p.b.addr}</span>
              <span className="w-[70px] text-mut">{HOW(p.how)}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

function FuncTable({ funcs, kind, sel, onPick, onGo }: { funcs: DFunc[]; kind: "added" | "removed"; sel: Sel; onPick: (f: DFunc) => void; onGo?: (f: DFunc) => void }) {
  const t = useT();
  const color = kind === "added" ? "#8be0a4" : "#ff9b9b";
  return (
    <table className="w-full text-[12px]">
      <tbody>
        {funcs.map((x) => {
          const active = (kind === "added" ? sel?.b : sel?.a) === x.addr;
          return (
            <tr key={x.addr} className={`border-b border-line/50 cursor-pointer ${active ? "bg-[#24324d]" : "hover:bg-[#161b26]"}`} onClick={() => onPick(x)} onDoubleClick={() => onGo?.(x)}>
              <td className="px-3 w-6" style={{ color }}>{kind === "added" ? "+" : "−"}</td>
              <td className="px-2 mono py-1">{x.name}</td>
              <td className="px-2 mono text-mut">{x.addr}</td>
              <td className="px-2 text-mut">{x.size} B · {t("diff.blocks", { n: x.blocks })}</td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

function SidePane({ sbs, onClose }: { sbs: SideBySide | null; onClose: () => void }) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null);
  const rows = sbs?.rows ?? [];
  const v = useVirtualizer({ count: rows.length, getScrollElement: () => ref.current, estimateSize: () => 19, overscan: 30 });
  const counts = useMemo(() => {
    const c = { same: 0, changed: 0, added: 0, removed: 0 };
    for (const r of rows) c[r.status]++;
    return c;
  }, [rows]);
  const bg: Record<string, string> = { same: "transparent", changed: "#2c2716", added: "#14281c", removed: "#2c1618" };
  return (
    <div className="flex-1 min-w-0 flex flex-col">
      <div className="flex items-center gap-3 px-3 py-1.5 border-b border-line text-[12px] shrink-0">
        <span className="mono truncate">
          <span className="text-[#ff9b9b]">{sbs?.name_a || "—"}</span> ↔ <span className="text-[#8be0a4]">{sbs?.name_b || "—"}</span>
        </span>
        <span className="text-mut whitespace-nowrap">
          {t("diff.same", { n: counts.same })} · <span className="text-[#f0c060]">{t("diff.changedLines", { n: counts.changed })}</span> · <span className="text-[#8be0a4]">+{counts.added}</span> · <span className="text-[#ff9b9b]">−{counts.removed}</span>
        </span>
        <button className="btn ml-auto" onClick={onClose}>✕</button>
      </div>
      <div ref={ref} className="flex-1 overflow-auto mono text-[11.5px] selectable">
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((it) => {
            const r = rows[it.index];
            return (
              <div key={it.key} className="flex whitespace-pre" style={{ position: "absolute", top: 0, left: 0, right: 0, height: 19, transform: `translateY(${it.start}px)`, background: bg[r.status] }}>
                <span className="w-4 text-center text-mut">{r.status === "same" ? "" : r.status === "changed" ? "~" : r.status === "added" ? "+" : "−"}</span>
                <span className="w-1/2 overflow-hidden text-ellipsis pr-2">
                  {r.a && (
                    <>
                      <span className="text-[#566074]">{r.a.addr.slice(-8)} </span>
                      {r.a.text}
                    </>
                  )}
                </span>
                <span className="w-1/2 overflow-hidden text-ellipsis border-l border-line pl-2">
                  {r.b && (
                    <>
                      <span className="text-[#566074]">{r.b.addr.slice(-8)} </span>
                      {r.b.text}
                    </>
                  )}
                </span>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
