// Laboratorio: todas las herramientas de Reva (las mismas que el servidor MCP)
// con un formulario generado a partir de su esquema y el resultado con su
// evidencia. Sirve para lo que no tiene pantalla propia: artefactos (APK, IPA,
// .deb, firmware, crashes…), ejecución en vivo, navegador, Frida, Ghidra/IDA,
// parches, verificación de reconstrucciones, tweaks Theos y entornos.
import { useEffect, useMemo, useState } from "react";
import { labCall, labTools, LabTool } from "../ipc";
import { Key, useT } from "../i18n";
import { useStore } from "../store";

type Field = { name: string; type: string; description?: string; enumv?: string[]; def?: unknown; required: boolean };

function fields(tool: LabTool): Field[] {
  const props = tool.inputSchema?.properties ?? {};
  const req = new Set(tool.inputSchema?.required ?? []);
  return Object.entries(props)
    .filter(([k]) => k !== "detail" && k !== "offset" && k !== "limit")
    .map(([k, v]) => ({ name: k, type: v.type ?? "string", description: v.description, enumv: v.enum, def: v.default, required: req.has(k) }))
    .sort((a, b) => Number(b.required) - Number(a.required));
}

const GROUPS: [string, (n: string) => boolean][] = [
  ["lab.groupLive", (n) => /capture_process|compare_process|website_live|android_device|frida/.test(n)],
  ["lab.groupProviders", (n) => /doctor|manage_tools|update|external_|toolbox|providers|capabilities/.test(n)],
  ["lab.groupLab", (n) => /patch_binary|verify_reconstruction|theos|release_exposure|build_environment|godot/.test(n)],
  ["lab.groupArtifacts", (n) => /inspect_|analyze_android|analyze_javascript|compare_artifacts/.test(n)],
  ["lab.groupNative", () => true],
];

export function LabPanel() {
  const t = useT();
  const close = useStore((s) => s.setLabOpen);
  const [tools, setTools] = useState<LabTool[]>([]);
  const [q, setQ] = useState("");
  const [sel, setSel] = useState<string>("reva_doctor");
  const [vals, setVals] = useState<Record<string, string>>({});
  const [raw, setRaw] = useState(false);
  const [rawText, setRawText] = useState("{}");
  const [busy, setBusy] = useState(false);
  const [res, setRes] = useState<Record<string, any> | null>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    labTools().then((r) => setTools(r.tools)).catch((e) => setErr(String(e)));
  }, []);
  const tool = tools.find((x) => x.name === sel);
  const fs = useMemo(() => (tool ? fields(tool) : []), [tool]);

  const grouped = useMemo(() => {
    const f = q.toLowerCase();
    const list = tools.filter((x) => !f || x.name.includes(f) || (x.description ?? "").toLowerCase().includes(f));
    const out: [string, LabTool[]][] = GROUPS.map(([g]) => [g, []]);
    for (const x of list) {
      const i = GROUPS.findIndex(([, m]) => m(x.name));
      out[i][1].push(x);
    }
    return out.filter(([, l]) => l.length);
  }, [tools, q]);

  function args(): Record<string, unknown> {
    if (raw) return JSON.parse(rawText || "{}");
    const a: Record<string, unknown> = {};
    for (const f of fs) {
      const v = vals[f.name];
      if (v === undefined || v === "") continue;
      if (f.type === "integer" || f.type === "number") a[f.name] = Number(v);
      else if (f.type === "boolean") a[f.name] = v === "true";
      else if (f.type === "array" || f.type === "object") a[f.name] = JSON.parse(v);
      else a[f.name] = v;
    }
    a.detail = "complete";
    return a;
  }

  async function run() {
    setBusy(true);
    setErr(null);
    setRes(null);
    try {
      const r = await labCall(sel, args());
      setRes(r);
    } catch (e) {
      setErr(String(e));
    } finally {
      setBusy(false);
    }
  }

  const sc = res?.structuredContent;
  const isErr = res?.isError === true;
  const summary = typeof res?.content?.[0]?.text === "string" ? res.content[0].text.split("\n")[0] : "";

  return (
    <div className="fixed inset-0 z-20 bg-black/60 grid place-items-center" data-testid="lab">
      <div className="w-[min(1280px,96vw)] h-[90vh] bg-panel border border-line rounded-xl flex flex-col overflow-hidden">
        <div className="h-10 shrink-0 flex items-center gap-3 px-3 border-b border-line">
          <span className="font-semibold">{t("lab.title")}</span>
          <span className="text-mut text-xs">{t("lab.subtitle", { n: String(tools.length) })}</span>
          <button className="btn ml-auto" onClick={() => close(false)}>{t("lab.close")}</button>
        </div>
        <div className="flex-1 flex min-h-0">
          <aside className="w-72 shrink-0 border-r border-line flex flex-col min-h-0">
            <input className="m-2 px-2 py-1 rounded bg-bg border border-line text-[12.5px]" placeholder={t("lab.filter")} value={q} onChange={(e) => setQ(e.target.value)} />
            <div className="flex-1 overflow-auto px-1 pb-2">
              {grouped.map(([g, l]) => (
                <div key={g} className="mb-2">
                  <div className="text-[11px] uppercase tracking-wider text-mut px-2 py-1">{t(g as Key)}</div>
                  {l.map((x) => (
                    <button key={x.name} onClick={() => { setSel(x.name); setVals({}); setRes(null); setErr(null); }}
                      className={`block w-full text-left px-2 py-0.5 rounded mono text-[12px] truncate ${sel === x.name ? "bg-[#24324d] text-fg" : "text-mut hover:text-fg"}`} title={x.description}>
                      {x.name.replace(/^reva_/, "")}
                    </button>
                  ))}
                </div>
              ))}
            </div>
          </aside>
          <section className="w-[400px] shrink-0 border-r border-line flex flex-col min-h-0">
            {tool && (
              <div className="flex-1 overflow-auto p-3 space-y-2">
                <div className="mono text-[13px] text-fg">{tool.name}</div>
                <p className="text-[12.5px] text-mut leading-snug">{tool.description}</p>
                <label className="flex items-center gap-2 text-[12px] text-mut">
                  <input type="checkbox" checked={raw} onChange={(e) => { setRaw(e.target.checked); setRawText(JSON.stringify(args(), null, 2)); }} />
                  {t("lab.rawJson")}
                </label>
                {raw ? (
                  <textarea className="w-full h-64 mono text-[12px] bg-bg border border-line rounded p-2" value={rawText} onChange={(e) => setRawText(e.target.value)} />
                ) : (
                  fs.map((f) => (
                    <div key={f.name}>
                      <div className="text-[12px]"><span className="mono">{f.name}</span>{f.required && <span className="text-[#ff7b72]"> *</span>} <span className="text-mut">({f.type})</span></div>
                      {f.description && <div className="text-[11.5px] text-mut leading-snug">{f.description}</div>}
                      {f.enumv ? (
                        <select className="w-full px-2 py-1 rounded bg-bg border border-line text-[12.5px]" value={vals[f.name] ?? ""} onChange={(e) => setVals({ ...vals, [f.name]: e.target.value })}>
                          <option value="">{f.def !== undefined ? `(${String(f.def)})` : ""}</option>
                          {f.enumv.map((o) => <option key={o} value={o}>{o}</option>)}
                        </select>
                      ) : f.type === "boolean" ? (
                        <select className="w-full px-2 py-1 rounded bg-bg border border-line text-[12.5px]" value={vals[f.name] ?? ""} onChange={(e) => setVals({ ...vals, [f.name]: e.target.value })}>
                          <option value="">{f.def !== undefined ? `(${String(f.def)})` : ""}</option>
                          <option value="true">true</option>
                          <option value="false">false</option>
                        </select>
                      ) : (
                        <input className="w-full px-2 py-1 rounded bg-bg border border-line mono text-[12px]"
                          placeholder={f.type === "array" ? '["…"]' : f.type === "object" ? "{…}" : f.def !== undefined ? String(f.def) : ""}
                          value={vals[f.name] ?? ""} onChange={(e) => setVals({ ...vals, [f.name]: e.target.value })} />
                      )}
                    </div>
                  ))
                )}
              </div>
            )}
            <div className="p-3 border-t border-line">
              <button className="w-full px-3 py-1.5 rounded-md font-semibold text-white bg-gradient-to-r from-[#2d6cdf] to-[#7c5cff] disabled:opacity-60" disabled={busy || !tool} onClick={() => void run()} data-testid="lab-run">
                {busy ? t("lab.running") : t("lab.run")}
              </button>
            </div>
          </section>
          <section className="flex-1 min-w-0 flex flex-col min-h-0">
            {err && <div className="m-3 p-2 rounded border border-[#ff7b72] text-[#ff7b72] text-[12.5px]">{err}</div>}
            {res && (
              <div className="flex-1 overflow-auto p-3 space-y-2">
                {isErr ? (
                  <div className="p-2 rounded border border-[#ff7b72] text-[12.5px]">
                    <div className="text-[#ff7b72] font-semibold">{sc?.error?.code}</div>
                    <div>{sc?.error?.message}</div>
                    {sc?.error?.remediation?.action && <div className="text-mut mono text-[11.5px]">→ {sc.error.remediation.action}</div>}
                  </div>
                ) : (
                  <>
                    <div className="text-[13.5px] text-fg">{summary}</div>
                    <div className="text-[11.5px] text-mut mono">
                      {sc?.evidence_id} · {t("lab.coverage")}: {sc?.coverage?.status}{sc?.coverage?.note ? ` (${sc.coverage.note})` : ""}
                    </div>
                    {(sc?.limitations ?? []).map((l: any, i: number) => (
                      <div key={i} className="text-[12px] text-[#e3b341]">⚠ [{l.code}] {l.message}</div>
                    ))}
                    <pre className="mono text-[11.5px] leading-snug whitespace-pre-wrap break-all bg-bg border border-line rounded p-2" data-testid="lab-result">
                      {JSON.stringify(sc?.normalized_result, null, 2)}
                    </pre>
                  </>
                )}
              </div>
            )}
            {!res && !err && <div className="m-auto text-mut text-[13px] px-6 text-center">{t("lab.hint")}</div>}
          </section>
        </div>
      </div>
    </div>
  );
}
