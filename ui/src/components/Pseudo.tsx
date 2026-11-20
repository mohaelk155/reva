// Pestaña "Pseudo-C": decompilador ARM64 (F5 / Tab alternan con el desensamblado).
import { Fragment, useEffect, useMemo, useState } from "react";
import { api, errText, Pseudo } from "../ipc";
import { useStore } from "../store";
import { useT } from "../i18n";

const KW = new Set(["if", "else", "while", "do", "for", "switch", "case", "break", "continue", "return", "goto", "void", "char", "int", "unsigned", "__int64", "__int128", "__int16", "__int8", "__fastcall", "_BYTE", "_WORD", "_DWORD", "_QWORD", "_OWORD", "__asm__"]);
const TOKEN = /("(?:[^"\\]|\\.)*"|@"(?:[^"\\]|\\.)*"|\/\/.*$|\b0x[0-9a-fA-F]+\b|\b\d+\b|[A-Za-z_$][\w$.:]*|\[[+-]\[[^\]]*\]\]|.)/g;

function Highlight({ text }: { text: string }) {
  const parts = text.match(TOKEN) ?? [];
  return (
    <>
      {parts.map((p, i) => {
        let cls = "";
        if (p.startsWith("//")) cls = "text-mut italic";
        else if (p.startsWith('"') || p.startsWith('@"')) cls = "text-[#e6c07b]";
        else if (/^(0x[0-9a-f]+|\d+)$/i.test(p)) cls = "text-[#d19a66]";
        else if (KW.has(p)) cls = "text-[#c678dd]";
        else if (/^(a\d+|v\d+|t\d+|q\d+|var_[0-9A-F]+|arg_[0-9A-F]+)$/.test(p)) cls = "text-[#9cdcfe]";
        else if (/^(loc|sub)_[0-9A-F]+$/.test(p)) cls = "text-acc";
        else if (/^[A-Za-z_$][\w$.:]*$/.test(p) && text.slice(text.indexOf(p) + p.length).trimStart().startsWith("(")) cls = "text-[#61afef]";
        return cls ? <span key={i} className={cls}>{p}</span> : <Fragment key={i}>{p}</Fragment>;
      })}
    </>
  );
}

export function PseudoTab() {
  const t = useT();
  const view = useStore((s) => s.view);
  const rev = useStore((s) => s.rev);
  const selected = useStore((s) => s.selected);
  const goTo = useStore((s) => s.goTo);
  const select = useStore((s) => s.select);
  const [code, setCode] = useState<Pseudo | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const fn = view?.start ?? null;

  useEffect(() => {
    if (!fn) return;
    let live = true;
    setBusy(true);
    setErr(null);
    api
      .decompile(fn)
      .then((d) => live && setCode(d))
      .catch((e) => live && (setErr(errText(e)), setCode(null)))
      .finally(() => live && setBusy(false));
    return () => {
      live = false;
    };
  }, [fn, rev]);

  const text = useMemo(() => code?.lines.map((l) => l.text).join("\n") ?? "", [code]);

  if (!fn) return <div className="flex-1 grid place-items-center text-mut text-sm">{t("pseudo.empty")}</div>;
  return (
    <div className="flex-1 flex flex-col min-h-0">
      <div className="flex items-center gap-3 px-3 py-1.5 border-b border-line shrink-0 text-xs">
        <span className="mono text-fg truncate">{code?.signature ?? view?.name}</span>
        {busy && <span className="inline-block w-3 h-3 border-2 border-white/30 border-t-white rounded-full animate-spin" />}
        {code && <span className="text-mut">{t("pseudo.lines", { n: code.lines.length, ms: code.ms.toFixed(1) })}</span>}
        <span className="ml-auto text-mut">{t("pseudo.toggle")}</span>
        <button className="text-mut hover:text-acc" onClick={() => void navigator.clipboard.writeText(text)} disabled={!code}>
          {t("common.copy")}
        </button>
      </div>
      {err && <div className="m-3 p-2 rounded border border-line text-warn text-sm">{err}</div>}
      {code && code.warnings.length > 0 && <div className="px-3 py-1 text-[11.5px] text-warn border-b border-line">⚠ {code.warnings.join(" · ")}</div>}
      <div className="flex-1 overflow-auto py-2">
        {code?.lines.map((l, i) => (
          <div
            key={i}
            className={`mono text-[12.5px] leading-[20px] px-3 whitespace-pre cursor-default flex ${l.addr && l.addr === selected ? "bg-[#24324d]" : "hover:bg-white/5"}`}
            onClick={() => l.addr && void select(l.addr)}
            onDoubleClick={() => l.addr && void goTo(l.addr)}
            title={l.addr ?? undefined}
          >
            <span className="w-[86px] shrink-0 text-mut/60 select-none">{l.addr ? l.addr.replace(/^0x0*/, "") : ""}</span>
            <span>
              <Highlight text={l.text} />
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
