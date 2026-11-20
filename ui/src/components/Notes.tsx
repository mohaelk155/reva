// Pestaña "Notas": notas libres + tus comentarios y renombres (persisten en SQLite).
import { useEffect, useRef, useState } from "react";
import { api, errText, Marks } from "../ipc";
import { useStore } from "../store";
import { useT } from "../i18n";

export function NotesTab() {
  const t = useT();
  const rev = useStore((s) => s.rev);
  const goTo = useStore((s) => s.goTo);
  const toast = useStore((s) => s.toast);
  const [text, setText] = useState<string | null>(null);
  const [marks, setMarks] = useState<Marks | null>(null);
  const [saved, setSaved] = useState(true);
  const timer = useRef<number | null>(null);

  useEffect(() => {
    void api.getNotes().then(setText).catch(() => setText(""));
  }, []);
  useEffect(() => {
    void api.userMarks().then(setMarks).catch((e) => toast(errText(e), true));
  }, [rev]); // eslint-disable-line react-hooks/exhaustive-deps

  const onChange = (v: string) => {
    setText(v);
    setSaved(false);
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      api
        .setNotes(v)
        .then(() => setSaved(true))
        .catch((e) => toast(errText(e), true));
    }, 500);
  };

  return (
    <div className="flex-1 flex min-h-0" data-testid="notes-tab">
      <div className="flex-1 flex flex-col min-w-0 border-r border-line">
        <div className="px-4 py-2 border-b border-line bg-panel text-[12px] flex gap-3 items-center">
          <span className="font-semibold text-[13px]">{t("notes.title")}</span>
          <span className="text-mut">{saved ? t("notes.saved") : t("notes.saving")}</span>
          <span className="ml-auto text-mut mono text-[11px] truncate" title={marks?.db}>
            {marks?.db ? `SQLite · ${marks.db}` : t("notes.noDb")} · sha256 {marks?.sha256.slice(0, 12)}…
          </span>
        </div>
        {marks?.db_error && <div className="px-4 py-1 text-[12px] text-[#ff8080]">{marks.db_error}</div>}
        <textarea
          className="flex-1 bg-transparent outline-none resize-none p-4 text-[13px] leading-relaxed selectable"
          value={text ?? ""}
          disabled={text === null}
          placeholder={t("notes.placeholder")}
          onChange={(e) => onChange(e.target.value)}
          spellCheck={false}
        />
      </div>
      <div className="w-[420px] shrink-0 overflow-auto p-3 text-[12.5px]">
        <h3 className="text-[11px] uppercase tracking-wider text-mut mb-1">{t("notes.comments", { n: marks?.comments.length ?? 0 })}</h3>
        {marks?.comments.map((m) => (
          <div key={m.addr} className="py-1 px-1.5 rounded hover:bg-panel2 cursor-pointer" onClick={() => void goTo(m.addr)}>
            <div className="mono text-acc text-[11.5px]">
              {m.addr} <span className="text-mut">{m.place}</span>
            </div>
            <div className="text-warn">{m.text}</div>
          </div>
        ))}
        <h3 className="text-[11px] uppercase tracking-wider text-mut mt-4 mb-1">{t("notes.renames", { n: marks?.names.length ?? 0 })}</h3>
        {marks?.names.map((m) => (
          <div key={m.addr} className="py-0.5 px-1.5 rounded hover:bg-panel2 cursor-pointer mono text-[11.5px]" onClick={() => void goTo(m.addr)}>
            <span className="text-acc">{m.addr}</span> {m.text}
          </div>
        ))}
      </div>
    </div>
  );
}
