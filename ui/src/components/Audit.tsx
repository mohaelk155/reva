// Pestaña "Informe": ANALIZAR TODO con progreso en vivo, hallazgos navegables y exportación.
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { useMemo, useState } from "react";
import { api, AuditTable, errText, Finding, Severity, StageResult } from "../ipc";
import { STAGE_TITLES, useStore } from "../store";
import type { Key } from "../i18n";
import { useT } from "../i18n";

const SEV: Record<Severity, { label: string; color: string; bg: string; rank: number }> = {
  high: { label: "alta", color: "#ff6b6b", bg: "#3a1d22", rank: 3 },
  medium: { label: "media", color: "#f0a35e", bg: "#3a2a1b", rank: 2 },
  low: { label: "baja", color: "#e8d07d", bg: "#35321d", rank: 1 },
  info: { label: "info", color: "#6cb6ff", bg: "#1b2a3d", rank: 0 },
};

let lastStage: number | null = null;
let lastMin: Severity = "info";

/** Navega: si la dirección está en código abre el desensamblado; si no, la muestra en el inspector. */
async function nav(addr: string) {
  const st = useStore.getState();
  await st.select(addr);
  if (useStore.getState().inspect?.functionStart) await st.goTo(addr);
}

function Addr({ a }: { a?: string }) {
  const t = useT();
  if (!a) return null;
  return (
    <button className="mono text-acc hover:underline text-[12px]" onClick={() => void nav(a)} title={t("common.goToAddress")}>
      {a}
    </button>
  );
}

export function AuditTab() {
  const t = useT();
  const meta = useStore((s) => s.meta);
  const report = useStore((s) => s.audit);
  const running = useStore((s) => s.auditRunning);
  const stages = useStore((s) => s.auditStages);
  const live = useStore((s) => s.auditLive);
  const analyzeAll = useStore((s) => s.analyzeAll);
  const [sel, setSel] = useState<number | null>(lastStage);
  const [minSev, setMinSev] = useState<Severity>(lastMin);
  const pick = (n: number | null) => {
    lastStage = n;
    setSel(n);
  };
  const setMin = (s: Severity) => {
    lastMin = s;
    setMinSev(s);
  };

  const done = stages.filter((s) => s.status === "done").length;
  const total = report ? report.stages.reduce((n, s) => n + s.findings.length, 0) : live.length;

  return (
    <div className="flex-1 flex min-h-0" data-testid="audit-tab">
      {/* Etapas */}
      <aside className="w-[280px] shrink-0 border-r border-line flex flex-col min-h-0 bg-[#10131a]">
        <div className="p-3 border-b border-line">
          <button
            className="w-full py-2.5 rounded-lg font-semibold tracking-wide text-white bg-gradient-to-r from-[#2d6cdf] to-[#7c5cff] hover:brightness-110 disabled:opacity-60"
            onClick={() => void analyzeAll()}
            disabled={running || !meta}
          >
            {running ? t("audit.analyzing", { n: done }) : report ? t("audit.rerun") : t("audit.run")}
          </button>
          <div className="mt-2 h-1.5 rounded bg-line overflow-hidden">
            <div className="h-full bg-gradient-to-r from-[#2d6cdf] to-[#7c5cff] transition-all duration-300" style={{ width: `${(done / 14) * 100}%` }} />
          </div>
          <div className="mt-1.5 text-[11.5px] text-mut flex justify-between">
            <span>{t("audit.stagesDone", { n: done })}</span>
            <span>{t("audit.findingsCount", { n: total })}{report ? ` · ${report.total_ms.toFixed(0)} ms` : ""}</span>
          </div>
        </div>
        <div className="flex-1 overflow-auto py-1">
          <StageRow n={null} title={t("audit.summaryAll")} active={sel === null} onClick={() => pick(null)} status={report ? "done" : running ? "running" : "pending"} />
          {STAGE_TITLES.map((st, i) => {
            const s = stages[i];
            const r = report?.stages[i];
            const top = r?.findings.reduce<Severity | null>((m, f) => (!m || SEV[f.severity].rank > SEV[m].rank ? f.severity : m), null);
            return <StageRow key={st} n={i + 1} title={t(`stages.s${i + 1}` as Key)} active={sel === i + 1} onClick={() => pick(i + 1)} status={s.status} ms={s.ms} findings={s.findings} top={top ?? undefined} />;
          })}
        </div>
        {report && <ExportBar file={report.file} />}
      </aside>

      {/* Contenido */}
      <section className="flex-1 overflow-auto min-w-0 selectable">
        {!report && !running && live.length === 0 && <Intro onRun={() => void analyzeAll()} />}
        {!report && (running || live.length > 0) && (
          <div className="p-5">
            <h2 className="text-[15px] font-semibold mb-3">{t("audit.live")}</h2>
            {[...live].reverse().slice(0, 200).map((f, i) => (
              <FindingCard key={i} f={f} compact />
            ))}
          </div>
        )}
        {report && sel === null && <Overview minSev={minSev} setMin={setMin} pick={pick} />}
        {report && sel !== null && report.stages[sel - 1] && <StageView s={report.stages[sel - 1]} minSev={minSev} setMin={setMin} />}
      </section>
    </div>
  );
}

function StageRow(p: { n: number | null; title: string; active: boolean; onClick: () => void; status: string; ms?: number; findings?: number; top?: Severity }) {
  return (
    <button
      onClick={p.onClick}
      className={`w-full text-left px-3 py-1.5 flex items-center gap-2 text-[12.5px] ${p.active ? "bg-[#1c2740]" : "hover:bg-[#161b26]"}`}
      data-testid={p.n ? `stage-${p.n}` : "stage-all"}
    >
      <span className="w-5 text-right mono text-mut text-[11px]">{p.n ?? "Σ"}</span>
      <span className="w-4 grid place-items-center">
        {p.status === "done" && <span className="text-cm">✓</span>}
        {p.status === "running" && <span className="inline-block w-3 h-3 border-2 border-acc/30 border-t-acc rounded-full animate-spin" />}
        {p.status === "pending" && <span className="w-1.5 h-1.5 rounded-full bg-line" />}
      </span>
      <span className={`flex-1 truncate ${p.status === "pending" ? "text-mut" : ""}`}>{p.title}</span>
      {p.findings !== undefined && p.findings > 0 && (
        <span className="text-[10.5px] px-1.5 rounded mono" style={{ background: p.top ? SEV[p.top].bg : "#222838", color: p.top ? SEV[p.top].color : "#b9c2d3" }}>
          {p.findings}
        </span>
      )}
      {p.ms !== undefined && <span className="text-[10.5px] text-mut mono w-[52px] text-right">{p.ms < 10 ? p.ms.toFixed(1) : p.ms.toFixed(0)} ms</span>}
    </button>
  );
}

function Intro({ onRun }: { onRun: () => void }) {
  const t = useT();
  return (
    <div className="h-full grid place-items-center p-8">
      <div className="max-w-[620px] text-center">
        <div className="text-4xl mb-3">⚡</div>
        <h2 className="text-xl font-semibold mb-2">{t("audit.analyzeAll")}</h2>
        <p className="text-mut mb-5">
          {t("audit.intro")}
        </p>
        <button className="btn-primary px-6 py-2" onClick={onRun}>
          {t("audit.start")} <kbd className="ml-2">Ctrl Shift A</kbd>
        </button>
      </div>
    </div>
  );
}

function SevFilter({ minSev, setMin, counts }: { minSev: Severity; setMin: (s: Severity) => void; counts: Record<Severity, number> }) {
  const t = useT();
  return (
    <div className="flex gap-1.5 items-center text-[12px]">
      <span className="text-mut mr-1">{t("audit.showFrom")}</span>
      {(["high", "medium", "low", "info"] as Severity[]).map((s) => (
        <button
          key={s}
          onClick={() => setMin(s)}
          className="px-2 py-0.5 rounded border"
          style={{ borderColor: SEV[s].rank >= SEV[minSev].rank ? SEV[s].color : "#262c39", color: SEV[s].rank >= SEV[minSev].rank ? SEV[s].color : "#7c869a", background: minSev === s ? SEV[s].bg : "transparent" }}
        >
          {t(`sev.${s}` as Key)} · {counts[s]}
        </button>
      ))}
    </div>
  );
}

function countBy(fs: Finding[]): Record<Severity, number> {
  const c: Record<Severity, number> = { high: 0, medium: 0, low: 0, info: 0 };
  for (const f of fs) c[f.severity]++;
  return c;
}

const bySev = (a: Finding, b: Finding) => SEV[b.severity].rank - SEV[a.severity].rank;

function Overview({ minSev, setMin, pick }: { minSev: Severity; setMin: (s: Severity) => void; pick: (n: number) => void }) {
  const t = useT();
  const r = useStore((s) => s.audit)!;
  const all = useMemo(() => r.stages.flatMap((s) => s.findings), [r]);
  const shown = all.filter((f) => SEV[f.severity].rank >= SEV[minSev].rank).sort(bySev);
  const score = r.score.value;
  const scoreColor = score >= 7 ? "#ff6b6b" : score >= 4 ? "#f0a35e" : "#7fd18b";
  return (
    <div className="p-5 max-w-[1100px]">
      <div className="flex gap-4 mb-5 items-start">
        <div className="rounded-xl border border-line bg-panel px-5 py-4 flex items-center gap-4 shrink-0" data-testid="score">
          <div className="text-[46px] font-bold leading-none" style={{ color: scoreColor }}>
            {score.toFixed(1)}
            <span className="text-mut text-[16px] font-normal">/10</span>
          </div>
          <div>
            <div className="font-semibold">{t("audit.difficulty")}</div>
            <div className="text-mut text-[12px]">{score >= 7 ? t("audit.veryProtected") : score >= 4 ? t("audit.mediumProtection") : t("audit.lowProtection")}</div>
          </div>
        </div>
        <div className="flex-1 rounded-xl border border-line bg-panel px-4 py-3">
          <div className="text-[12px] text-mut mb-1">{t("audit.whatAdds")}</div>
          <div className="flex flex-wrap gap-1.5">
            {r.score.reasons.length === 0 && <span className="text-mut text-[12px]">{t("audit.nothing")}</span>}
            {r.score.reasons.map(([w, p]) => (
              <span key={w} className="text-[11.5px] px-2 py-0.5 rounded bg-[#222838]">
                <b className="text-warn">+{p.toFixed(1)}</b> {w}
              </span>
            ))}
          </div>
        </div>
      </div>
      <h2 className="text-[15px] font-semibold mb-2">{t("audit.executive")}</h2>
      <ul className="mb-5 space-y-1.5 text-[13px]" data-testid="summary">
        {r.summary.map((s, i) => {
          const [head, ...rest] = s.split(": ");
          return (
            <li key={i} className="flex gap-2">
              <span className="text-acc">•</span>
              <span>
                <b>{head}:</b> {rest.join(": ")}
              </span>
            </li>
          );
        })}
      </ul>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-2 mb-5">
        {r.stages.slice(0, 13).map((s) => {
          const c = countBy(s.findings);
          return (
            <button key={s.number} onClick={() => pick(s.number)} className="rounded-lg border border-line bg-panel px-2 py-1.5 text-left hover:border-[#3a4458]">
              <div className="text-[10.5px] text-mut truncate">
                {s.number}. {s.title}
              </div>
              <div className="flex gap-1 mt-0.5 mono text-[11.5px]">
                {(["high", "medium", "low"] as Severity[]).map((k) => (c[k] ? <span key={k} style={{ color: SEV[k].color }}>{c[k]}</span> : null))}
                {!c.high && !c.medium && !c.low && <span className="text-mut">—</span>}
              </div>
            </button>
          );
        })}
      </div>
      <div className="flex items-center justify-between mb-2">
        <h2 className="text-[15px] font-semibold">{t("audit.findingsN", { n: shown.length })}</h2>
        <SevFilter minSev={minSev} setMin={setMin} counts={countBy(all)} />
      </div>
      {shown.map((f, i) => (
        <FindingCard key={i} f={f} showStage />
      ))}
    </div>
  );
}

function StageView({ s, minSev, setMin }: { s: StageResult; minSev: Severity; setMin: (s: Severity) => void }) {
  const t = useT();
  const shown = s.findings.filter((f) => SEV[f.severity].rank >= SEV[minSev].rank).sort(bySev);
  return (
    <div className="p-5 max-w-[1100px]">
      <div className="flex items-baseline gap-3 mb-3">
        <h2 className="text-[17px] font-semibold">
          {s.number}. {s.title}
        </h2>
        <span className="text-mut text-[12px] mono">{s.elapsed_ms.toFixed(1)} ms</span>
      </div>
      {s.facts.length > 0 && (
        <div className="grid grid-cols-[minmax(160px,auto)_1fr] gap-x-4 gap-y-1 text-[12.5px] mb-4 rounded-lg border border-line bg-panel px-4 py-3">
          {s.facts.map(([k, v]) => (
            <FactRow key={k} k={k} v={v} />
          ))}
        </div>
      )}
      {s.findings.length > 0 && (
        <div className="flex items-center justify-between mb-2">
          <h3 className="font-semibold">{t("audit.findingsN", { n: shown.length })}</h3>
          <SevFilter minSev={minSev} setMin={setMin} counts={countBy(s.findings)} />
        </div>
      )}
      {shown.map((f, i) => (
        <FindingCard key={i} f={f} />
      ))}
      {s.tables.map((t, i) => (
        <TableView key={i} t={t} />
      ))}
    </div>
  );
}

function FactRow({ k, v }: { k: string; v: string }) {
  return (
    <>
      <span className="text-mut">{k}</span>
      <span className="break-words">{v}</span>
    </>
  );
}

function FindingCard({ f, compact, showStage }: { f: Finding; compact?: boolean; showStage?: boolean }) {
  const t = useT();
  const [open, setOpen] = useState(!compact);
  const sv = SEV[f.severity];
  const ev = f.evidence;
  const [all, setAll] = useState(false);
  const list = all ? ev : ev.slice(0, 8);
  const stageNo = STAGE_TITLES.findIndex((_, i) => useStore.getState().audit?.stages[i]?.stage === f.stage) + 1;
  return (
    <div className="rounded-lg border border-line bg-[#12151c] mb-2 overflow-hidden" style={{ borderLeft: `4px solid ${sv.color}` }} data-testid="finding">
      <div className="px-3 py-2 flex items-start gap-2 cursor-pointer" onClick={() => setOpen(!open)}>
        <span className="text-[10.5px] px-1.5 rounded uppercase font-semibold mt-0.5 shrink-0" style={{ background: sv.bg, color: sv.color }}>
          {t(`sev.${f.severity}` as Key)}
        </span>
        <div className="flex-1 min-w-0">
          <div className="font-medium text-[13px] break-words">{f.title}</div>
          {open && <div className="text-[12.5px] text-[#b9c2d3] mt-1">{f.detail}</div>}
        </div>
        <div className="shrink-0 flex items-center gap-2 text-[11px] text-mut">
          {showStage && stageNo > 0 && <span>{t("audit.stage", { n: stageNo })}</span>}
          <span title={t("audit.confidence")}>conf. {t(`sev.${f.confidence}` as Key)}</span>
          <span onClick={(e) => e.stopPropagation()}>
            <Addr a={f.address} />
          </span>
        </div>
      </div>
      {open && ev.length > 0 && (
        <ul className="px-3 pb-2 pl-[70px] space-y-0.5">
          {list.map((e, i) => (
            <li key={i} className="text-[12px] flex gap-2">
              {e.address ? <Addr a={e.address} /> : <span className="text-mut">·</span>}
              <span className="mono text-[11.5px] break-all text-[#c9d1de]">{e.text}</span>
            </li>
          ))}
          {ev.length > 8 && !all && (
            <li>
              <button className="text-acc text-[11.5px]" onClick={() => setAll(true)}>
                {t("common.more", { n: ev.length - 8 })}
              </button>
            </li>
          )}
        </ul>
      )}
      {open && f.undo && (
        <div className="mx-3 mb-2 ml-[70px] px-3 py-1.5 rounded bg-[#122019] text-[12px] border border-[#1e3a2b]">
          <b className="text-cm">{t("audit.undo")}</b> {f.undo}
        </div>
      )}
    </div>
  );
}

function TableView({ t }: { t: AuditTable }) {
  const tt = useT();
  const [limit, setLimit] = useState(100);
  return (
    <div className="mt-5">
      <h3 className="font-semibold mb-1.5 text-[13.5px]">
        {t.title} <span className="text-mut font-normal text-[12px]">({t.rows.length})</span>
      </h3>
      <div className="overflow-auto rounded-lg border border-line">
        <table className="w-full text-[12px] border-collapse">
          <thead>
            <tr className="bg-panel">
              {t.columns.map((c) => (
                <th key={c} className="text-left px-2.5 py-1.5 font-medium text-mut border-b border-line whitespace-nowrap">
                  {c}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {t.rows.slice(0, limit).map((row, i) => (
              <tr key={i} className="border-b border-line/60 hover:bg-[#161b26]">
                {row.map((c, j) => (
                  <td key={j} className="px-2.5 py-1 align-top break-words max-w-[520px]">
                    {c.address ? (
                      <button className="text-left hover:underline" onClick={() => void nav(c.address!)}>
                        <span className={j === 0 ? "mono" : ""}>{c.text}</span> {!c.text.includes(c.address) && <span className="mono text-acc text-[11px]">{c.address}</span>}
                      </button>
                    ) : (
                      c.text
                    )}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {t.rows.length > limit && (
        <button className="text-acc text-[12px] mt-1" onClick={() => setLimit(limit + 500)}>
          {tt("audit.showMore", { n: t.rows.length - limit })}
        </button>
      )}
    </div>
  );
}

function ExportBar({ file }: { file: string }) {
  const t = useT();
  const toast = useStore((s) => s.toast);
  const stem = file.replace(/\.[^.]+$/, "");
  const doExport = async (fmt: string, label: string) => {
    try {
      const path = await saveDialog({ title: t("audit.saveReport", { f: label }), defaultPath: `${stem}_${t("audit.reportName")}.${fmt}`, filters: [{ name: label, extensions: [fmt] }] });
      if (!path) return;
      const out = await api.exportAudit(fmt, path);
      toast(t("audit.saved", { p: out }));
    } catch (e) {
      toast(errText(e), true);
    }
  };
  return (
    <div className="p-3 border-t border-line">
      <div className="text-[11.5px] text-mut mb-1.5">{t("audit.exportReport")}</div>
      <div className="flex gap-1.5">
        <button className="btn flex-1 justify-center" onClick={() => void doExport("html", "HTML")} title={t("audit.htmlTitle")}>
          HTML
        </button>
        <button className="btn flex-1 justify-center" onClick={() => void doExport("md", "Markdown")}>
          MD
        </button>
        <button className="btn flex-1 justify-center" onClick={() => void doExport("json", "JSON")}>
          JSON
        </button>
      </div>
    </div>
  );
}
