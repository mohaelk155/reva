// Barra de herramientas, búsqueda global, barra de estado, diálogos y avisos.
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { forwardRef, useEffect, useImperativeHandle, useRef, useState } from "react";
import { api, errText, Hit, Xrefs } from "../ipc";
import { CenterTab, useStore } from "../store";
import { EmulateDialog } from "./Emulate";
import { currentLang, useLang } from "../i18n";
import { useT } from "../i18n";
import { tNow } from "../i18n";

/** Selector de idioma: ES | EN (el activo resaltado). Cambia la UI al instante. */
export function LangSwitch() {
  const lang = useLang((s) => s.lang);
  const setLang = useLang((s) => s.setLang);
  return (
    <div className="flex rounded border border-line overflow-hidden text-[11px] font-semibold shrink-0" data-testid="lang-switch">
      {(["es", "en"] as const).map((l) => (
        <button
          key={l}
          onClick={() => setLang(l)}
          className={`px-1.5 py-0.5 ${lang === l ? "bg-acc/25 text-white" : "text-mut hover:text-fg"}`}
          aria-pressed={lang === l}
          data-testid={`lang-${l}`}
        >
          {l.toUpperCase()}
        </button>
      ))}
    </div>
  );
}

function AboutDialog() {
  const t = useT();
  const setDialog = useStore((s) => s.setDialog);
  return (
    <Modal title={t("about.title")} onClose={() => setDialog(null)}>
      <div className="flex gap-4 items-start text-[13px]">
        <Logo size={56} />
        <div className="space-y-2">
          <div className="font-semibold">Reva · {t("about.version", { v: "0.2.0" })} · {currentLang().toUpperCase()}</div>
          <p className="text-mut">{t("about.text")}</p>
          <p className="text-mut">{t("about.license")}</p>
          <div>
            <div className="text-[11px] uppercase text-mut mb-1">{t("about.shortcuts")}</div>
            <div className="text-[12px]">{t("about.shortcutsList")}</div>
          </div>
          <div className="flex items-center gap-2 pt-1">
            <span className="text-[11px] uppercase text-mut">{t("about.language")}</span>
            <LangSwitch />
          </div>
        </div>
      </div>
      <div className="flex justify-end mt-4">
        <button className="btn" onClick={() => setDialog(null)}>
          {t("common.close")}
        </button>
      </div>
    </Modal>
  );
}

export async function pickDiff() {
  const path = await openDialog({ multiple: false, directory: false, title: tNow("chrome.pickDiffTitle") });
  if (typeof path === "string") await useStore.getState().openDiff(path);
}

export async function pickAndOpen() {
  const path = await openDialog({ multiple: false, directory: false, title: tNow("chrome.pickOpenTitle") });
  if (typeof path === "string") await useStore.getState().open(path);
}

export function Toolbar({ onSearch }: { onSearch: () => void }) {
  const t = useT();
  const meta = useStore((s) => s.meta);
  const tab = useStore((s) => s.tab);
  const hasDiff = useStore((s) => s.diff !== null || s.diffBusy);
  const setTab = useStore((s) => s.setTab);
  const setDialog = useStore((s) => s.setDialog);
  const back = useStore((s) => s.back);
  const forward = useStore((s) => s.forward);
  const history = useStore((s) => s.history);
  const future = useStore((s) => s.future);
  const analyzeAll = useStore((s) => s.analyzeAll);
  const running = useStore((s) => s.auditRunning);
  const consoleOpen = useStore((s) => s.consoleOpen);
  const toggleConsole = useStore((s) => s.toggleConsole);
  const setLabOpen = useStore((s) => s.setLabOpen);
  const tabs: [CenterTab, string][] = [
    ["audit", t("chrome.tabReport")],
    ...(hasDiff ? ([["diff", "Diff"]] as [CenterTab, string][]) : []),
    ["disasm", t("chrome.tabDisasm")],
    ["pseudo", t("chrome.tabPseudo")],
    ["graph", t("chrome.tabGraph")],
    ["functions", t("chrome.tabFunctions")],
    ["strings", t("chrome.tabStrings")],
    ["classes", t("chrome.tabClasses")],
    ["notes", t("chrome.tabNotes")],
    ["info", t("chrome.tabInfo")],
  ];
  return (
    <header className="h-11 shrink-0 flex items-center gap-2 px-3 border-b border-line bg-panel">
      <Logo />
      <span className="font-semibold tracking-wide mr-2">Reva</span>
      {meta && <span className="text-mut text-xs mono mr-2 truncate max-w-[220px]">{meta.file} · {meta.arch}</span>}
      <button className="btn" onClick={() => void pickAndOpen()} title={t("chrome.openTitle")}>
        {t("chrome.open")}
      </button>
      {meta && (
        <>
          <button className="btn" onClick={back} disabled={!history.length} title={t("chrome.backTitle")}>
            ←
          </button>
          <button className="btn" onClick={forward} disabled={!future.length} title={t("chrome.forwardTitle")}>
            →
          </button>
          <button className="btn" onClick={() => setDialog({ kind: "goto" })} title={t("chrome.gotoTitle")}>
            {t("chrome.goto")}
          </button>
          <button className="btn" onClick={onSearch} title={t("chrome.searchTitle")}>
            {t("chrome.search")}
          </button>
          <button className="btn" onClick={() => setDialog({ kind: "export" })} title={t("chrome.exportTitle")}>
            {t("chrome.export")}
          </button>
          <button className="btn" onClick={() => void pickDiff()} title={t("chrome.diffTitle")} data-testid="diff-btn">
            Diff…
          </button>
          <button className={`btn ${consoleOpen ? "border-acc text-white" : ""}`} onClick={() => toggleConsole()} title={t("chrome.pythonTitle")} data-testid="python-btn">
            Python
          </button>
          <button className="btn" onClick={() => setLabOpen(true)} title={t("lab.buttonTitle")} data-testid="lab-btn">
            {t("lab.button")}
          </button>
          <button
            className="ml-1 px-3 py-1 rounded-md text-[12.5px] whitespace-nowrap font-semibold tracking-wide text-white bg-gradient-to-r from-[#2d6cdf] to-[#7c5cff] hover:brightness-110 disabled:opacity-60 flex items-center gap-1.5"
            onClick={() => void analyzeAll()}
            disabled={running}
            title={t("chrome.analyzeTitle")}
            data-testid="analyze-all"
          >
            {running ? <span className="inline-block w-3 h-3 border-2 border-white/40 border-t-white rounded-full animate-spin" /> : "⚡"}
            {t("chrome.analyzeAll")}
          </button>
          <LangSwitch />
          <button className="btn" onClick={() => setDialog({ kind: "about" })} title={t("chrome.about")}>
            ⓘ
          </button>
          <nav className="ml-auto flex gap-1">
            {tabs.map(([t, l]) => (
              <button key={t} onClick={() => setTab(t)} className={`px-3 py-1 rounded text-[12.5px] ${tab === t ? "bg-[#24324d] text-fg" : "text-mut hover:text-fg"}`}>
                {l}
              </button>
            ))}
          </nav>
        </>
      )}
      {!meta && (
        <div className="ml-auto flex items-center gap-2">
          <button className="btn" onClick={() => setLabOpen(true)} title={t("lab.buttonTitle")} data-testid="lab-btn">
            {t("lab.button")}
          </button>
          <LangSwitch />
          <button className="btn" onClick={() => setDialog({ kind: "about" })} title={t("chrome.about")}>
            ⓘ
          </button>
        </div>
      )}
    </header>
  );
}

export function Logo({ size = 22 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
      <defs>
        <linearGradient id="lg" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#7cc0ff" />
          <stop offset="1" stopColor="#7c5cff" />
        </linearGradient>
      </defs>
      <rect x="2" y="2" width="60" height="60" rx="14" fill="#11151d" />
      <path d="M32 10 L52 46 L12 46 Z" fill="none" stroke="url(#lg)" strokeWidth="4.5" strokeLinejoin="round" />
      <path d="M32 10 L32 46 M22 28 L42 28" stroke="url(#lg)" strokeWidth="2.5" opacity=".7" />
    </svg>
  );
}

export type SearchHandle = { focus: () => void };

export const SearchBar = forwardRef<SearchHandle>(function SearchBar(_, ref) {
  const t = useT();
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<Hit[]>([]);
  const [idx, setIdx] = useState(0);
  const [openList, setOpenList] = useState(false);
  const [ms, setMs] = useState<number | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const goTo = useStore((s) => s.goTo);
  const select = useStore((s) => s.select);
  useImperativeHandle(ref, () => ({ focus: () => input.current?.focus() }));

  useEffect(() => {
    if (!q.trim()) {
      setHits([]);
      return;
    }
    const t = setTimeout(async () => {
      const t0 = performance.now();
      try {
        const r = await api.search(q, 80);
        setMs(performance.now() - t0);
        setHits(r);
        setIdx(0);
      } catch {
        setHits([]);
      }
    }, 80);
    return () => clearTimeout(t);
  }, [q]);

  const pick = (h: Hit | undefined) => {
    if (!h) return;
    setOpenList(false);
    input.current?.blur();
    if (h.kind === "string" || h.kind === "class" || h.kind === "symbol" || h.kind === "import") void select(h.address);
    else void goTo(h.address);
  };

  return (
    <div className="relative shrink-0 border-t border-line bg-panel px-3 py-1.5" data-testid="searchbar">
      {openList && hits.length > 0 && (
        <div className="absolute bottom-full left-3 right-3 mb-1 max-h-[50vh] overflow-auto rounded-lg border border-line bg-[#121620] shadow-2xl">
          {hits.map((h, i) => (
            <div
              key={h.kind + h.address + i}
              onMouseDown={(e) => {
                e.preventDefault();
                pick(h);
              }}
              className={`flex gap-3 px-3 py-1 cursor-pointer ${i === idx ? "bg-[#24324d]" : "hover:bg-panel2"}`}
            >
              <span className={`w-[70px] shrink-0 text-[11px] uppercase ${kindColor(h.kind)}`}>{h.kind}</span>
              <span className="mono text-[12.5px] truncate flex-1">{h.label}</span>
              <span className="mono text-[11.5px] text-mut shrink-0">{h.address}</span>
              <span className="text-[11.5px] text-mut w-[140px] truncate shrink-0">{h.detail}</span>
            </div>
          ))}
        </div>
      )}
      <div className="flex items-center gap-2">
        <span className="text-mut">⌕</span>
        <input
          ref={input}
          value={q}
          onChange={(e) => {
            setQ(e.target.value);
            setOpenList(true);
          }}
          onFocus={() => setOpenList(true)}
          onBlur={() => setTimeout(() => setOpenList(false), 120)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") setIdx((i) => Math.min(i + 1, hits.length - 1));
            else if (e.key === "ArrowUp") setIdx((i) => Math.max(i - 1, 0));
            else if (e.key === "Enter") pick(hits[idx]);
            else if (e.key === "Escape") {
              setOpenList(false);
              input.current?.blur();
            } else return;
            e.preventDefault();
          }}
          placeholder={t("chrome.searchPlaceholder")}
          className="flex-1 bg-transparent outline-none text-[13px] py-0.5"
          data-testid="search-input"
        />
        {q && <span className="text-mut text-[11px] mono">{t("chrome.results", { n: hits.length })}{ms !== null ? ` · ${ms.toFixed(0)} ms` : ""}</span>}
      </div>
    </div>
  );
});

function kindColor(k: string) {
  return ({ function: "text-acc", method: "text-mn", string: "text-str", import: "text-cm", class: "text-fg", address: "text-warn" } as Record<string, string>)[k] ?? "text-mut";
}

export function StatusBar() {
  const t = useT();
  const meta = useStore((s) => s.meta);
  const selected = useStore((s) => s.selected);
  const loading = useStore((s) => s.loading);
  return (
    <footer className="h-6 shrink-0 flex items-center gap-4 px-3 text-[11.5px] text-mut bg-[#0b0d12] border-t border-line">
      <span className={loading ? "text-warn" : "text-cm"}>{loading ?? t("chrome.ready")}</span>
      {meta && (
        <>
          <span>{t("chrome.statusFunctions", { n: meta.functions.toLocaleString() })}</span>
          <span>{meta.strings.toLocaleString()} strings</span>
          <span>{t("chrome.statusClasses", { c: meta.classes, m: meta.methods })}</span>
          <span>
            msgSend {meta.msgsendsResolved}/{meta.msgsends}
          </span>
          <span>{t("chrome.statusCoverage", { p: meta.coverage.toFixed(1) })}</span>
          <span>{meta.loadMs.toFixed(0)} ms</span>
          {meta.encrypted && <span className="text-warn">{t("chrome.encrypted")}</span>}
          {selected && <span className="ml-auto mono">{selected}</span>}
        </>
      )}
    </footer>
  );
}

export function Toasts() {
  const toasts = useStore((s) => s.toasts);
  return (
    <div className="fixed top-14 right-4 flex flex-col gap-2 z-50">
      {toasts.map((t) => (
        <div key={t.id} className={`px-3 py-2 rounded-lg shadow-xl text-[12.5px] max-w-[420px] border ${t.error ? "bg-[#2a1416] border-[#5a2a2e] text-[#ffb4b4]" : "bg-[#132019] border-[#24442f] text-[#b9f0c6]"}`}>
          {t.text}
        </div>
      ))}
    </div>
  );
}

function Modal({ title, children, onClose }: { title: string; children: React.ReactNode; onClose: () => void }) {
  return (
    <div className="fixed inset-0 bg-black/50 grid place-items-start justify-center pt-[12vh] z-40" onMouseDown={onClose}>
      <div className="w-[560px] max-w-[90vw] rounded-xl border border-line bg-panel shadow-2xl" onMouseDown={(e) => e.stopPropagation()}>
        <div className="px-4 py-2.5 border-b border-line font-medium">{title}</div>
        <div className="p-4">{children}</div>
      </div>
    </div>
  );
}

function PromptDialog({ title, initial, placeholder, onSubmit }: { title: string; initial: string; placeholder: string; onSubmit: (v: string) => Promise<void> }) {
  const t = useT();
  const setDialog = useStore((s) => s.setDialog);
  const [v, setV] = useState(initial);
  const [err, setErr] = useState("");
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    ref.current?.focus();
    ref.current?.select();
  }, []);
  const submit = async () => {
    try {
      await onSubmit(v);
      setDialog(null);
    } catch (e) {
      setErr(errText(e));
    }
  };
  return (
    <Modal title={title} onClose={() => setDialog(null)}>
      <input
        ref={ref}
        value={v}
        onChange={(e) => setV(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") void submit();
          if (e.key === "Escape") setDialog(null);
        }}
        placeholder={placeholder}
        className="input w-full mono"
        data-testid="prompt-input"
      />
      {err && <div className="text-[#ff8b8b] text-xs mt-2">{err}</div>}
      <div className="text-mut text-xs mt-2">
        <kbd>Enter</kbd> {t("chrome.promptHelp")} · <kbd>Esc</kbd> {t("common.cancel").toLowerCase()}
      </div>
    </Modal>
  );
}

function XrefsDialog({ addr }: { addr: string }) {
  const t = useT();
  const setDialog = useStore((s) => s.setDialog);
  const goTo = useStore((s) => s.goTo);
  const [x, setX] = useState<Xrefs | null>(null);
  useEffect(() => {
    void api.xrefs(addr).then(setX);
  }, [addr]);
  const list = (items: Xrefs["to"], useFrom: boolean) =>
    items.map((r, i) => (
      <div
        key={i}
        className="flex gap-3 px-2 py-[2px] cursor-pointer hover:bg-panel2 rounded"
        onClick={() => {
          setDialog(null);
          void goTo(useFrom ? r.from : r.to);
        }}
      >
        <span className="w-[64px] text-mut text-[11px]">{r.kind}</span>
        <span className="mono text-[12px] text-mut w-[120px]">{useFrom ? r.from : r.to}</span>
        <span className="mono text-[12px] text-acc truncate">{r.desc}</span>
      </div>
    ));
  return (
    <Modal title={t("chrome.xrefsTitle", { name: x?.name ?? addr })} onClose={() => setDialog(null)}>
      {!x ? (
        <div className="text-mut">{t("common.loading")}</div>
      ) : (
        <div className="max-h-[55vh] overflow-auto text-[12.5px]">
          <div className="text-mut text-[11px] uppercase mb-1">{t("chrome.toHere", { n: x.to.length })}</div>
          {list(x.to, true)}
          <div className="text-mut text-[11px] uppercase mt-3 mb-1">{t("chrome.fromHere", { n: x.from.length })}</div>
          {list(x.from, false)}
        </div>
      )}
    </Modal>
  );
}

function ExportDialog() {
  const t = useT();
  const setDialog = useStore((s) => s.setDialog);
  const meta = useStore((s) => s.meta);
  const view = useStore((s) => s.view);
  const toast = useStore((s) => s.toast);
  const cls = view?.name.match(/^[-+]\[([^ (]+)/)?.[1];
  const [kind, setKind] = useState(cls ? "class" : "all");
  const [value, setValue] = useState(cls ?? "");
  const [depth, setDepth] = useState(1);
  const [format, setFormat] = useState("html");
  const [busy, setBusy] = useState(false);
  const run = async () => {
    const stem = (meta?.file ?? "reva").replace(/\.[^.]+$/, "");
    const path = await saveDialog({ defaultPath: `${stem}_${(value || kind).replace(/[^\w-]+/g, "_")}.${format}`, filters: [{ name: format.toUpperCase(), extensions: [format] }] });
    if (!path) return;
    setBusy(true);
    try {
      const r = await api.exportAnalysis({ kind, value, depth, format, path });
      toast(t("chrome.exported", { n: r.functions, path: r.path, kb: (r.bytes / 1024).toFixed(1) }));
      setDialog(null);
    } catch (e) {
      toast(errText(e), true);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal title={t("chrome.exportTitleDlg")} onClose={() => setDialog(null)}>
      <div className="grid grid-cols-[120px_1fr] gap-y-3 items-center text-[13px]">
        <span className="text-mut">{t("chrome.selection")}</span>
        <select className="input" value={kind} onChange={(e) => setKind(e.target.value)}>
          <option value="class">{t("chrome.selClass")}</option>
          <option value="prefix">{t("chrome.selPrefix")}</option>
          <option value="contains">{t("chrome.selContains")}</option>
          <option value="function">{t("chrome.selFunction")}</option>
          <option value="all">{t("chrome.selAll")}</option>
        </select>
        {kind !== "all" && (
          <>
            <span className="text-mut">{t("chrome.value")}</span>
            <input className="input mono" value={value} onChange={(e) => setValue(e.target.value)} placeholder={kind === "prefix" ? "-[AuthGateViewController" : "AuthGateViewController"} />
          </>
        )}
        <span className="text-mut">{t("chrome.dependencies")}</span>
        <input className="input w-24" type="number" min={0} max={10} value={depth} onChange={(e) => setDepth(Number(e.target.value))} />
        <span className="text-mut">{t("chrome.format")}</span>
        <select className="input" value={format} onChange={(e) => setFormat(e.target.value)}>
          <option value="html">{t("chrome.fmtHtml")}</option>
          <option value="md">Markdown</option>
          <option value="txt">{t("chrome.fmtTxt")}</option>
          <option value="json">JSON</option>
        </select>
      </div>
      <div className="flex justify-end gap-2 mt-5">
        <button className="btn" onClick={() => setDialog(null)}>
          {t("common.cancel")}
        </button>
        <button className="btn-primary" disabled={busy} onClick={() => void run()}>
          {busy ? t("chrome.exporting") : t("chrome.exportEllipsis")}
        </button>
      </div>
    </Modal>
  );
}

export function Dialogs() {
  const t = useT();
  const d = useStore((s) => s.dialog);
  const goTo = useStore((s) => s.goTo);
  const refresh = useStore((s) => s.refresh);
  if (!d) return null;
  switch (d.kind) {
    case "emulate":
      return <EmulateDialog addr={d.addr} name={d.name} callSite={d.callSite} />;
    case "goto":
      return (
        <PromptDialog
          title={t("chrome.gotoDlg")}
          initial=""
          placeholder={t("chrome.gotoPh")}
          onSubmit={async (v) => {
            await goTo(await api.resolve(v));
          }}
        />
      );
    case "rename":
      return (
        <PromptDialog
          title={t("chrome.renameDlg", { addr: d.addr })}
          initial={d.current}
          placeholder={t("chrome.renamePh")}
          onSubmit={async (v) => {
            await api.rename(d.addr, v);
            await refresh();
          }}
        />
      );
    case "comment":
      return (
        <PromptDialog
          title={t("chrome.commentDlg", { addr: d.addr })}
          initial={d.current}
          placeholder={t("chrome.commentPh")}
          onSubmit={async (v) => {
            await api.setComment(d.addr, v);
            await refresh();
          }}
        />
      );
    case "xrefs":
      return <XrefsDialog addr={d.addr} />;
    case "export":
      return <ExportDialog />;
    case "about":
      return <AboutDialog />;
  }
}
