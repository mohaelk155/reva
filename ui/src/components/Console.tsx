// Consola Python (compatible con IDAPython) en la parte inferior.
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { KeyboardEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api } from "../ipc";
import { useStore } from "../store";
import { useT } from "../i18n";

const history: string[] = [];
const ADDR = /\b0x[0-9a-fA-F]{6,16}\b/g;

/** Texto con direcciones clicables. */
function Linked({ text }: { text: string }) {
  const goTo = useStore((s) => s.goTo);
  const parts: (string | JSX.Element)[] = [];
  let last = 0;
  for (const m of text.matchAll(ADDR)) {
    const i = m.index ?? 0;
    if (i > last) parts.push(text.slice(last, i));
    const a = m[0];
    parts.push(
      <button key={i} className="text-acc hover:underline" onClick={() => void goTo(a)}>
        {a}
      </button>,
    );
    last = i + a.length;
  }
  if (last < text.length) parts.push(text.slice(last));
  return <>{parts}</>;
}

export function Console() {
  const t = useT();
  const lines = useStore((s) => s.con);
  const running = useStore((s) => s.pyRunning);
  const py = useStore((s) => s.py);
  const pyRun = useStore((s) => s.pyRun);
  const clear = useStore((s) => s.conClear);
  const toggle = useStore((s) => s.toggleConsole);
  const [code, setCode] = useState("");
  const [hi, setHi] = useState(-1);
  const [height, setHeight] = useState(280);
  const out = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);

  useLayoutEffect(() => {
    const el = out.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [lines]);
  useEffect(() => input.current?.focus(), []);

  const run = () => {
    const c = code.replace(/\s+$/, "");
    if (!c.trim() || running) return;
    if (history[history.length - 1] !== c) history.push(c);
    setHi(-1);
    setCode("");
    void pyRun({ code: c });
  };

  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    const multi = code.includes("\n");
    if (e.key === "Enter" && !e.shiftKey) {
      // Un bloque abierto (`for …:`) pide más líneas; línea vacía al final lo cierra.
      const opensBlock = /:\s*$/.test(code.split("\n").pop() ?? "");
      if (opensBlock || (multi && !/\n\s*$/.test(code) && code.split("\n").pop()?.startsWith(" "))) {
        e.preventDefault();
        const indent = (code.split("\n").pop()?.match(/^\s*/)?.[0] ?? "") + (opensBlock ? "    " : "");
        setCode(code + "\n" + indent);
        return;
      }
      e.preventDefault();
      run();
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      setCode(code + "    ");
      return;
    }
    if ((e.key === "ArrowUp" || e.key === "ArrowDown") && !multi && history.length) {
      e.preventDefault();
      const n = e.key === "ArrowUp" ? (hi < 0 ? history.length - 1 : Math.max(0, hi - 1)) : hi < 0 ? -1 : hi + 1;
      if (n < 0 || n >= history.length) {
        setHi(-1);
        setCode("");
      } else {
        setHi(n);
        setCode(history[n]);
      }
    }
    if (e.key === "l" && e.ctrlKey) {
      e.preventDefault();
      clear();
    }
  };

  const runFile = async () => {
    const p = await openDialog({ multiple: false, directory: false, title: t("console.runScriptDlg"), filters: [{ name: "Python", extensions: ["py"] }] });
    if (typeof p === "string") await pyRun({ file: p });
  };

  const startDrag = (e: React.MouseEvent) => {
    const y0 = e.clientY;
    const h0 = height;
    const move = (ev: MouseEvent) => setHeight(Math.max(120, Math.min(window.innerHeight - 200, h0 + (y0 - ev.clientY))));
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const rows = Math.min(8, code.split("\n").length);
  return (
    <section className="shrink-0 border-t border-line bg-[#0b0d12] flex flex-col" style={{ height }} data-testid="console">
      <div className="h-1 cursor-ns-resize hover:bg-acc/40" onMouseDown={startDrag} />
      <div className="flex items-center gap-2 px-3 py-1 border-b border-line text-[12px]">
        <span className="font-semibold">Python</span>
        <span className="text-mut mono text-[11px]">{py ? `${py.version}` : "…"}</span>
        {running && (
          <span className="flex items-center gap-1.5 text-acc">
            <span className="inline-block w-3 h-3 border-2 border-acc/30 border-t-acc rounded-full animate-spin" /> {t("console.running")}
          </span>
        )}
        <div className="ml-auto flex gap-1.5">
          <button className="btn" onClick={() => void runFile()} disabled={running} title={t("console.runFileTitle")}>
            {t("console.runFile")}
          </button>
          <button className="btn" onClick={() => void api.pyStop()} disabled={!running} title={t("console.stopTitle")}>
            {t("console.stop")}
          </button>
          <button className="btn" onClick={clear} title={t("console.clearTitle")}>
            {t("console.clear")}
          </button>
          <button className="btn" onClick={() => toggle(false)} title={t("console.closeTitle")}>
            ✕
          </button>
        </div>
      </div>
      <div ref={out} className="flex-1 overflow-auto px-3 py-1.5 mono text-[12px] leading-[1.45] selectable" onClick={() => window.getSelection()?.isCollapsed && input.current?.focus()}>
        {lines.map((l, i) => (
          <pre
            key={i}
            className={`whitespace-pre-wrap break-words ${l.kind === "err" ? "text-[#ff8080]" : l.kind === "info" ? "text-mut" : l.kind === "in" ? "text-[#9fc3ff]" : "text-fg"}`}
          >
            {l.kind === "in" ? l.text.split("\n").map((t, j) => (j ? "... " : ">>> ") + t).join("\n") : <Linked text={l.text.replace(/\n$/, "")} />}
          </pre>
        ))}
      </div>
      <div className="flex items-start gap-2 px-3 py-1.5 border-t border-line">
        <span className="mono text-[12px] text-acc pt-[3px]">{code.includes("\n") ? "..." : ">>>"}</span>
        <textarea
          ref={input}
          value={code}
          onChange={(e) => setCode(e.target.value)}
          onKeyDown={onKey}
          rows={rows}
          spellCheck={false}
          placeholder={running ? t("console.runningPh") : "idc.get_func_name(here())  ·  [hex(f.start) for f in reva.functions()][:5]"}
          className="flex-1 bg-transparent outline-none resize-none mono text-[12px] leading-[1.45] text-fg placeholder:text-[#4a5265]"
          data-testid="console-input"
        />
      </div>
    </section>
  );
}
