// Panel izquierdo: funciones, clases ObjC, segmentos e imports.
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, ClassT, FnRow } from "../ipc";
import { useStore } from "../store";
import { useT } from "../i18n";

type Tab = "functions" | "classes" | "segments" | "imports";

export function Structure() {
  const t = useT();
  const [tab, setTab] = useState<Tab>("classes");
  const meta = useStore((s) => s.meta);
  const tree = useStore((s) => s.tree);
  const tabs: [Tab, string, number | undefined][] = [
    ["classes", t("structure.classes"), tree?.classes.length],
    ["functions", t("structure.funcs"), meta?.functions],
    ["segments", t("structure.segments"), tree?.segments.length],
    ["imports", "Imports", tree?.imports.length],
  ];
  return (
    <aside className="w-[310px] shrink-0 border-r border-line bg-panel flex flex-col min-h-0" data-testid="structure">
      <div className="flex text-xs border-b border-line shrink-0">
        {tabs.map(([t, label, n]) => (
          <button key={t} onClick={() => setTab(t)} className={`flex-1 py-2 text-[11.5px] whitespace-nowrap ${tab === t ? "text-fg border-b-2 border-acc" : "text-mut hover:text-fg"}`}>
            {label}
            {n !== undefined && <span className="text-mut text-[10.5px]"> {n}</span>}
          </button>
        ))}
      </div>
      {tab === "functions" && <FunctionList />}
      {tab === "classes" && <ClassTree />}
      {tab === "segments" && <Segments />}
      {tab === "imports" && <Imports />}
    </aside>
  );
}

function Filter({ value, onChange, placeholder }: { value: string; onChange: (v: string) => void; placeholder: string }) {
  return (
    <input
      value={value}
      onChange={(e) => onChange(e.target.value)}
      placeholder={placeholder}
      className="m-2 px-2 py-1.5 rounded bg-bg border border-line text-[12.5px] outline-none focus:border-acc shrink-0"
    />
  );
}

const CHUNK = 400;

/** Lista de funciones paginada bajo demanda (aguanta cientos de miles). */
export function FunctionList() {
  const t = useT();
  const [filter, setFilter] = useState("");
  const [total, setTotal] = useState(0);
  const [pages, setPages] = useState<Record<number, FnRow[]>>({});
  const rev = useStore((s) => s.rev);
  const view = useStore((s) => s.view);
  const goTo = useStore((s) => s.goTo);
  const parent = useRef<HTMLDivElement>(null);
  const loading = useRef(new Set<number>());

  useEffect(() => {
    let alive = true;
    loading.current.clear();
    void api.functions(filter, 0, CHUNK).then((p) => {
      if (!alive) return;
      setTotal(p.total);
      setPages({ 0: p.items });
    });
    return () => {
      alive = false;
    };
  }, [filter, rev]);

  const v = useVirtualizer({ count: total, getScrollElement: () => parent.current, estimateSize: () => 22, overscan: 20 });
  const items = v.getVirtualItems();
  useEffect(() => {
    for (const it of items) {
      const pg = Math.floor(it.index / CHUNK);
      if (!pages[pg] && !loading.current.has(pg)) {
        loading.current.add(pg);
        void api.functions(filter, pg * CHUNK, CHUNK).then((p) => setPages((old) => ({ ...old, [pg]: p.items })));
      }
    }
  }, [items, pages, filter]);

  return (
    <>
      <Filter value={filter} onChange={setFilter} placeholder={t("structure.filterFunctions")} />
      <div ref={parent} className="flex-1 overflow-auto">
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {items.map((it) => {
            const row = pages[Math.floor(it.index / CHUNK)]?.[it.index % CHUNK];
            const active = row && view?.start === row.start;
            return (
              <div
                key={it.key}
                style={{ position: "absolute", top: 0, left: 0, right: 0, height: 22, transform: `translateY(${it.start}px)` }}
                className={`px-3 flex items-center gap-2 mono text-[12px] cursor-pointer ${active ? "bg-[#24324d]" : "hover:bg-panel2"}`}
                onClick={() => row && void goTo(row.start)}
                title={row ? `${row.name}\n${row.start} · ${row.size} B · ${t("structure.callersTip", { n: row.callers })}${row.flags.length ? " · " + row.flags.join(", ") : ""}` : ""}
              >
                <span className={`truncate ${row?.flags.includes("noreturn") ? "text-warn" : ""}`}>{row?.name ?? "…"}</span>
              </div>
            );
          })}
        </div>
      </div>
    </>
  );
}

function ClassTree() {
  const t = useT();
  const tree = useStore((s) => s.tree);
  const view = useStore((s) => s.view);
  const goTo = useStore((s) => s.goTo);
  const select = useStore((s) => s.select);
  const [filter, setFilter] = useState("");
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const classes = useMemo(() => {
    const q = filter.toLowerCase();
    return (tree?.classes ?? []).filter((c) => !q || c.name.toLowerCase().includes(q) || c.methods.some((m) => m.name.toLowerCase().includes(q)));
  }, [tree, filter]);
  if (!tree) return null;
  if (tree.classes.length === 0) return <div className="p-4 text-mut text-xs">{t("common.noClasses")}</div>;
  return (
    <>
      <Filter value={filter} onChange={setFilter} placeholder={t("structure.filterClasses")} />
      <div className="flex-1 overflow-auto pb-4 text-[12.5px]">
        {classes.map((c: ClassT) => {
          const isOpen = open[c.address] ?? (filter.length > 0 || classes.length <= 3);
          return (
            <div key={c.address + c.name}>
              <div
                className="px-2 py-[3px] flex items-center gap-1 cursor-pointer hover:bg-panel2"
                onClick={() => {
                  setOpen({ ...open, [c.address]: !isOpen });
                  void select(c.address);
                }}
              >
                <span className="w-3 text-mut">{isOpen ? "▾" : "▸"}</span>
                <span className={c.isCategory ? "text-str" : "text-fg font-medium"}>{c.name}</span>
                {c.superclass && <span className="text-mut text-[11px] truncate">: {c.superclass}</span>}
                <span className="ml-auto text-mut text-[11px]">{c.methods.length}</span>
              </div>
              {isOpen &&
                c.methods.map((m) => {
                  const active = m.imp && view?.start === m.imp;
                  return (
                    <div
                      key={m.kind + m.name}
                      className={`pl-7 pr-2 py-[2px] mono text-[12px] cursor-pointer truncate ${active ? "bg-[#24324d] text-fg" : "hover:bg-panel2 text-[#b8c0cf]"}`}
                      onClick={() => m.imp && void goTo(m.imp)}
                      title={`${m.kind}[${c.name} ${m.name}] @ ${m.imp ?? "?"}`}
                    >
                      <span className="text-mut">{m.kind} </span>
                      {m.name}
                    </div>
                  );
                })}
            </div>
          );
        })}
      </div>
    </>
  );
}

function Segments() {
  const tree = useStore((s) => s.tree);
  const select = useStore((s) => s.select);
  return (
    <div className="flex-1 overflow-auto p-2 text-[12px] mono">
      {tree?.segments.map((s) => (
        <div key={s.name + s.vmaddr} className="mb-2">
          <div className="text-fg cursor-pointer hover:text-acc" onClick={() => void select(s.vmaddr)}>
            {s.name} <span className="text-mut">{s.prot} {s.vmaddr}</span>
          </div>
          {s.sections.map((x) => (
            <div key={x.name + x.addr} className="pl-4 flex gap-2 cursor-pointer hover:bg-panel2 text-[#b8c0cf]" onClick={() => void select(x.addr)} title={x.kind}>
              <span className="w-[140px] truncate">{x.name}</span>
              <span className="text-mut">{x.addr}</span>
              <span className="text-mut ml-auto">{x.size.toLocaleString()}</span>
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}

function Imports() {
  const t = useT();
  const tree = useStore((s) => s.tree);
  const select = useStore((s) => s.select);
  const [filter, setFilter] = useState("");
  const list = (tree?.imports ?? []).filter(([n]) => n.toLowerCase().includes(filter.toLowerCase()));
  return (
    <>
      <Filter value={filter} onChange={setFilter} placeholder={t("structure.filterImports")} />
      <div className="flex-1 overflow-auto text-[12px] mono">
        {list.map(([name, addr]) => (
          <div key={addr} className="px-3 py-[2px] cursor-pointer hover:bg-panel2 truncate" onClick={() => void select(addr)} title={`${name} @ ${addr}`}>
            {name}
          </div>
        ))}
      </div>
    </>
  );
}
