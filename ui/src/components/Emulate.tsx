// Diálogo "Emular": ejecuta una función ARM64 (o una llamada con sus argumentos reales).
import { useEffect, useRef, useState } from "react";
import { api, EmuResult, errText } from "../ipc";
import { useStore } from "../store";
import { useT } from "../i18n";

/** Separa por comas respetando comillas: `"a,b", 0x10, buf:64` → 3 argumentos. */
function splitArgs(s: string): string[] {
  const out: string[] = [];
  let cur = "";
  let q = false;
  for (const c of s) {
    if (c === '"') q = !q;
    if (c === "," && !q) {
      if (cur.trim()) out.push(cur.trim());
      cur = "";
      continue;
    }
    cur += c;
  }
  if (cur.trim()) out.push(cur.trim());
  return out;
}

let lastArgs = "";

export function EmulateDialog({ addr, name, callSite }: { addr: string; name: string; callSite?: string }) {
  const t = useT();
  const setDialog = useStore((s) => s.setDialog);
  const goTo = useStore((s) => s.goTo);
  const [mode, setMode] = useState<"func" | "site">(callSite ? "site" : "func");
  const [args, setArgs] = useState(lastArgs);
  const [steps, setSteps] = useState(2_000_000);
  const [busy, setBusy] = useState(false);
  const [r, setR] = useState<EmuResult | null>(null);
  const [err, setErr] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);
  // Desde una instrucción BL: se ejecuta directamente (los argumentos ya son los reales).
  useEffect(() => {
    if (callSite) void run();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const run = async () => {
    setBusy(true);
    setErr("");
    lastArgs = args;
    try {
      setR(mode === "site" && callSite ? await api.emulate(callSite, [], true, steps) : await api.emulate(addr, splitArgs(args), false, steps));
    } catch (e) {
      setErr(errText(e));
      setR(null);
    } finally {
      setBusy(false);
    }
  };

  const Addr = ({ a }: { a: string }) => (
    <button className="text-acc hover:underline mono" onClick={() => void goTo(a).then(() => setDialog(null))}>
      {a}
    </button>
  );

  return (
    <div className="fixed inset-0 bg-black/50 grid place-items-start justify-center pt-[6vh] z-40" onMouseDown={() => setDialog(null)}>
      <div className="w-[860px] max-w-[94vw] max-h-[86vh] flex flex-col rounded-xl border border-line bg-panel shadow-2xl" onMouseDown={(e) => e.stopPropagation()} data-testid="emulate-dialog">
        <div className="px-4 py-2.5 border-b border-line font-medium flex items-center gap-2">
          {t("emulate.title")} <span className="mono text-acc">{name}</span>
          <span className="ml-auto text-[11.5px] text-mut font-normal">{t("emulate.subtitle")}</span>
        </div>
        <div className="p-4 space-y-2 border-b border-line">
          {callSite && (
            <div className="flex gap-3 text-[12.5px]">
              <label className="flex items-center gap-1.5">
                <input type="radio" checked={mode === "site"} onChange={() => setMode("site")} /> {t("emulate.callAt")} <span className="mono">{callSite}</span> {t("emulate.withRealArgs")}
              </label>
              <label className="flex items-center gap-1.5">
                <input type="radio" checked={mode === "func"} onChange={() => setMode("func")} /> {t("emulate.funcOwnArgs")}
              </label>
            </div>
          )}
          {mode === "func" && (
            <input
              ref={input}
              className="input w-full mono"
              value={args}
              onChange={(e) => setArgs(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void run();
                if (e.key === "Escape") setDialog(null);
              }}
              placeholder={t("emulate.argsPh")}
              data-testid="emulate-args"
            />
          )}
          <div className="flex items-center gap-2 text-[12px] text-mut">
            <span>{t("emulate.maxSteps")}</span>
            <input className="input !py-0.5 w-[120px] mono" type="number" value={steps} onChange={(e) => setSteps(Number(e.target.value) || 1)} />
            <button className="btn-primary ml-auto px-4" onClick={() => void run()} disabled={busy} data-testid="emulate-run">
              {busy ? t("emulate.running") : t("emulate.run")}
            </button>
          </div>
          {err && <div className="text-[#ff8080] text-[12.5px]">{err}</div>}
        </div>
        {r && (
          <div className="flex-1 overflow-auto p-4 text-[12.5px] space-y-3 selectable" data-testid="emulate-result">
            <div className="flex flex-wrap gap-x-5 gap-y-1">
              <span className={r.ok ? "text-cm" : "text-warn"}>{r.ok ? t("emulate.finished") : t("emulate.stopped")}: {r.stop}</span>
              <span className="text-mut">{t("emulate.steps", { n: r.steps.toLocaleString(), ms: r.ms.toFixed(1) })}</span>
            </div>
            <div className="rounded border border-line bg-[#12161e] px-3 py-2 mono">
              x0 = {r.x0} <span className="text-mut">({r.x0_dec})</span>
              {r.x0_string && <span className="text-str"> → "{r.x0_string}"</span>}
              {r.args.map((a) => (
                <div key={a} className="text-mut text-[11.5px]">{a}</div>
              ))}
            </div>
            {r.strings.length > 0 && (
              <div>
                <div className="text-[11px] uppercase tracking-wider text-mut mb-1">{t("emulate.memText")}</div>
                {r.strings.map(([a, s], i) => (
                  <div key={i} className="mono">
                    <span className="text-mut">{a}</span> <span className="text-str">"{s}"</span>
                  </div>
                ))}
              </div>
            )}
            {r.writes.length > 0 && (
              <div>
                <div className="text-[11px] uppercase tracking-wider text-mut mb-1">{t("emulate.memWritten", { n: r.writes.length })}</div>
                {r.writes.slice(0, 40).map((w) => (
                  <div key={w.addr} className="mono text-[11.5px] break-all">
                    <span className="text-acc">{w.addr}</span> <span className="text-mut">[{w.region}, {w.len} B]</span> {w.hex}
                  </div>
                ))}
              </div>
            )}
            {r.calls.length > 0 && (
              <div>
                <div className="text-[11px] uppercase tracking-wider text-mut mb-1">{t("emulate.importCalls", { n: r.calls.length })}</div>
                {r.calls.slice(-60).map((c, i) => (
                  <div key={i} className="mono text-[11.5px]">
                    <Addr a={c.at} /> {c.name}(x0={c.x0}, x1={c.x1}, x2={c.x2}) → {c.ret} {!c.emulated && <span className="text-mut">{t("emulate.notEmulated")}</span>}
                  </div>
                ))}
              </div>
            )}
            {r.trace.length > 0 && (
              <div>
                <div className="text-[11px] uppercase tracking-wider text-mut mb-1">{t("emulate.lastInsns")}</div>
                {r.trace.slice(-24).map((t, i) => (
                  <div key={i} className="mono text-[11.5px] text-[#b9c2d3] whitespace-pre">{t}</div>
                ))}
              </div>
            )}
            <details>
              <summary className="cursor-pointer text-mut text-[11.5px]">{t("emulate.registers")}</summary>
              <div className="grid grid-cols-4 gap-x-4 mono text-[11.5px] mt-1">
                {r.registers.map(([k, v]) => (
                  <div key={k}>
                    <span className="text-mut">{k}</span> {v}
                  </div>
                ))}
              </div>
            </details>
          </div>
        )}
      </div>
    </div>
  );
}
