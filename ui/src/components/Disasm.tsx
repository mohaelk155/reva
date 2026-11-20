// Vista de desensamblado virtualizada (solo se pintan las filas visibles).
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef } from "react";
import { Line } from "../ipc";
import { useStore } from "../store";
import { useT } from "../i18n";

type Row = { kind: "label"; text: string; addr: string } | { kind: "insn"; line: Line } | { kind: "gap" };

const ROW = 20;

export function Disasm() {
  const t = useT();
  const view = useStore((s) => s.view);
  const selected = useStore((s) => s.selected);
  const goTo = useStore((s) => s.goTo);
  const select = useStore((s) => s.select);
  const parent = useRef<HTMLDivElement>(null);

  const rows = useMemo<Row[]>(() => {
    const out: Row[] = [];
    for (const l of view?.lines ?? []) {
      if (l.label === "") {
        out.push({ kind: "gap" });
        continue;
      }
      if (l.label) out.push({ kind: "label", text: l.label, addr: l.addr });
      out.push({ kind: "insn", line: l });
    }
    return out;
  }, [view]);

  const v = useVirtualizer({ count: rows.length, getScrollElement: () => parent.current, estimateSize: () => ROW, overscan: 30 });

  // Lleva la línea seleccionada a la vista.
  useEffect(() => {
    if (!selected) return;
    const i = rows.findIndex((r) => r.kind === "insn" && r.line.addr === selected);
    if (i >= 0) v.scrollToIndex(i, { align: "center" });
  }, [selected, rows]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!view) {
    return <div className="flex-1 grid place-items-center text-mut">{t("common.selectFunction")}</div>;
  }

  return (
    <div className="flex-1 flex flex-col min-h-0">
      <FnHeader />
      <div ref={parent} className="flex-1 overflow-auto mono" tabIndex={0} data-testid="disasm">
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((vi) => {
            const r = rows[vi.index];
            const style = { position: "absolute" as const, top: 0, left: 0, right: 0, height: ROW, transform: `translateY(${vi.start}px)` };
            if (r.kind === "gap") {
              return <div key={vi.key} style={style} className="pl-24 text-[#4d5566]">{t("disasm.gap")}</div>;
            }
            if (r.kind === "label") {
              return (
                <div key={vi.key} style={style} className="pl-2 text-acc font-semibold whitespace-pre">
                  {r.text}:
                </div>
              );
            }
            const l = r.line;
            const sel = l.addr === selected;
            const parts = l.target ? splitTarget(l.operands) : null;
            return (
              <div
                key={vi.key}
                style={style}
                className={`flex whitespace-pre cursor-default ${sel ? "bg-[#24324d]" : "hover:bg-[#191f2b]"}`}
                onClick={() => void select(l.addr)}
                onDoubleClick={() => l.target && void goTo(l.target)}
                data-addr={l.addr}
              >
                <span className="w-[124px] pl-3 text-mut shrink-0">{l.addr.slice(2).padStart(12, " ")}</span>
                <span className="w-[76px] text-[#475066] shrink-0">{l.bytes}</span>
                <span className="w-[64px] text-mn shrink-0">{l.mnemonic}</span>
                <span className="w-[250px] shrink-0 overflow-hidden text-ellipsis">
                  {parts ? (
                    <>
                      {parts[0]}
                      <a
                        className="text-acc hover:underline cursor-pointer"
                        onClick={(e) => {
                          e.stopPropagation();
                          void goTo(l.target!);
                        }}
                      >
                        {parts[1]}
                      </a>
                    </>
                  ) : (
                    l.operands
                  )}
                </span>
                {l.comment && <span className="text-cm truncate" title={l.comment}>; {l.comment}</span>}
                {l.userComment && <span className="text-warn truncate pl-3">; {l.userComment}</span>}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

/** Separa el último operando (el destino con nombre) para hacerlo clicable. */
function splitTarget(ops: string): [string, string] {
  const i = ops.lastIndexOf(", ");
  return i >= 0 ? [ops.slice(0, i + 2), ops.slice(i + 2)] : ["", ops];
}

function FnHeader() {
  const t = useT();
  const view = useStore((s) => s.view)!;
  const goTo = useStore((s) => s.goTo);
  return (
    <div className="px-4 py-2 border-b border-line bg-panel shrink-0">
      <div className="flex items-baseline gap-3">
        <h2 className="mono text-[14px] font-semibold text-fg selectable truncate" title={view.name}>
          {view.name}
        </h2>
        <span className="text-mut text-xs shrink-0">
          {view.start}–{view.end} · {view.size} B · {view.insns} insn · {t("disasm.blocks", { n: view.blocks })} · {view.source}
        </span>
        {view.flags.map((f) => (
          <span key={f} className="text-[11px] px-1.5 rounded bg-panel2 text-warn shrink-0">
            {f}
          </span>
        ))}
      </div>
      {view.objcMethod && <div className="text-xs text-mut mono">{view.objcMethod}</div>}
      <div className="flex flex-col gap-1 mt-1 text-xs">
        <Chips label={t("disasm.calledFrom")} items={view.callers.map((c) => ({ key: c.from + c.kind, text: c.desc, sub: c.kind, addr: c.from }))} onClick={goTo} />
        <Chips
          label={t("disasm.calls")}
          items={view.callees.map((c) => ({ key: c.address, text: c.name, sub: c.external ? "import" : "", addr: c.address }))}
          onClick={goTo}
        />
      </div>
    </div>
  );
}

function Chips({ label, items, onClick }: { label: string; items: { key: string; text: string; sub: string; addr: string }[]; onClick: (a: string) => void }) {
  return (
    <div className="flex items-center gap-1 min-w-0 flex-wrap">
      <span className="text-mut shrink-0">{label} ({items.length}):</span>
      {items.slice(0, 12).map((it) => (
        <button key={it.key} onClick={() => onClick(it.addr)} className="mono text-[11.5px] px-1.5 rounded bg-panel2 hover:bg-[#263048] text-acc truncate max-w-[300px]" title={`${it.text} ${it.sub}`}>
          {it.text}
          {it.sub && <span className="text-mut"> {it.sub}</span>}
        </button>
      ))}
      {items.length > 12 && <span className="text-mut">+{items.length - 12}</span>}
      {items.length === 0 && <span className="text-mut">—</span>}
    </div>
  );
}
