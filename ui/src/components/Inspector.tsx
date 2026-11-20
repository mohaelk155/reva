// Panel derecho: todo sobre la dirección seleccionada.
import { useStore } from "../store";
import { useT } from "../i18n";

function Row({ k, v, mono = true }: { k: string; v?: string | number | null; mono?: boolean }) {
  if (v === undefined || v === null || v === "") return null;
  return (
    <div className="flex gap-2 py-[2px]">
      <span className="w-[86px] shrink-0 text-mut">{k}</span>
      <span className={`selectable ${k === "Bytes" ? "break-normal" : "break-all"} ${mono ? "mono text-[12px]" : ""}`}>{v}</span>
    </div>
  );
}

export function Inspector() {
  const t = useT();
  const i = useStore((s) => s.inspect);
  const goTo = useStore((s) => s.goTo);
  const setDialog = useStore((s) => s.setDialog);
  if (!i) {
    return <aside className="w-[300px] shrink-0 border-l border-line bg-panel p-4 text-mut text-xs">{t("inspector.empty")}</aside>;
  }
  const labelFor = i.name ?? i.function ?? i.address;
  return (
    <aside className="w-[300px] shrink-0 border-l border-line bg-panel flex flex-col min-h-0 text-[12.5px]" data-testid="inspector">
      <div className="px-3 py-2 border-b border-line">
        <div className="text-[11px] uppercase tracking-wider text-mut">Inspector · {i.kind}</div>
        <div className="mono text-[13px] text-fg break-all selectable">{labelFor}</div>
      </div>
      <div className="px-3 py-2 overflow-auto flex-1">
        <Row k={t("inspector.address")} v={i.address} />
        <Row k={t("inspector.name")} v={i.name} />
        <Row k={t("inspector.function")} v={i.function ? `${i.function}${i.offset ? ` +${i.offset.toString(16)}` : ""}` : null} />
        <Row k={t("inspector.section")} v={i.section} />
        <Row k="String" v={i.string ? `"${i.string}"` : null} />
        <Row k={t("inspector.category")} v={i.stringCategory} />
        <Row k="msgSend" v={i.msgsend} />
        <Row k="ivar" v={i.ivar} />
        <Row k="Bytes" v={i.bytes} />
        <Row k={t("inspector.comment")} v={i.comment} mono={false} />
        <div className="flex flex-wrap gap-2 mt-2">
          <button className="btn" onClick={() => setDialog({ kind: "rename", addr: i.functionStart && i.kind === "function" ? i.functionStart : i.address, current: i.name ?? "" })}>
            {t("inspector.rename")} <kbd>N</kbd>
          </button>
          <button className="btn" onClick={() => setDialog({ kind: "comment", addr: i.address, current: i.comment ?? "" })}>
            {t("inspector.commentBtn")} <kbd>;</kbd>
          </button>
          <button className="btn" onClick={() => setDialog({ kind: "xrefs", addr: i.address })}>
            Xrefs <kbd>X</kbd>
          </button>
          {i.functionStart && (
            <button
              className="btn"
              onClick={() => {
                const line = useStore.getState().view?.lines.find((l) => l.addr === i.address);
                const isCall = !!line && /^(bl|blr|blraa|blrab)$/.test(line.mnemonic);
                setDialog({ kind: "emulate", addr: i.functionStart!, name: i.function ?? i.functionStart!, callSite: isCall ? i.address : undefined });
              }}
              title={t("inspector.emulateTitle")}
            >
              {t("inspector.emulate")}
            </button>
          )}
          {i.functionStart && (
            <button
              className="btn"
              onClick={() => useStore.getState().setCg({ center: i.functionStart!, class: null, path_to: null })}
              title={t("inspector.callGraphTitle")}
            >
              {t("inspector.callGraph")}
            </button>
          )}
        </div>
        <h3 className="mt-4 mb-1 text-[11px] uppercase tracking-wider text-mut">
          {t("inspector.refsTo", { n: i.xrefsToTotal })}
        </h3>
        {i.xrefsTo.length === 0 && <div className="text-mut text-xs">—</div>}
        {i.xrefsTo.map((x) => (
          <div key={x.from + x.kind} className="flex gap-2 py-[1px] cursor-pointer hover:bg-panel2 rounded px-1" onClick={() => void goTo(x.from)}>
            <span className="w-[62px] shrink-0 text-mut text-[11px]">{x.kind}</span>
            <span className="mono text-[12px] text-acc truncate" title={`${x.desc} @ ${x.from}`}>
              {x.desc}
            </span>
          </div>
        ))}
        {i.xrefsFrom.length > 0 && (
          <>
            <h3 className="mt-4 mb-1 text-[11px] uppercase tracking-wider text-mut">{t("inspector.refsFrom")}</h3>
            {i.xrefsFrom.map((x) => (
              <div key={x.to + x.kind} className="flex gap-2 py-[1px] cursor-pointer hover:bg-panel2 rounded px-1" onClick={() => void goTo(x.to)}>
                <span className="w-[62px] shrink-0 text-mut text-[11px]">{x.kind}</span>
                <span className="mono text-[12px] text-acc truncate">{x.desc}</span>
              </div>
            ))}
          </>
        )}
      </div>
    </aside>
  );
}
