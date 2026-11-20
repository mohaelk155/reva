import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useRef, useState } from "react";
import { Dialogs, Logo, pickAndOpen, SearchBar, SearchHandle, StatusBar, Toasts, Toolbar } from "./components/Chrome";
import { AuditTab } from "./components/Audit";
import { Console } from "./components/Console";
import { listen } from "@tauri-apps/api/event";
import { DiffTab } from "./components/Diff";
import { NotesTab } from "./components/Notes";
import { PseudoTab } from "./components/Pseudo";
import { Disasm } from "./components/Disasm";
import { GraphTab } from "./components/Graph";
import { Inspector } from "./components/Inspector";
import { Structure } from "./components/Structure";
import { ClassesTab, FunctionsTab, InfoTab, StringsTab } from "./components/Tables";
import { api, inTauri, PyOut } from "./ipc";
import { useStore } from "./store";

export default function App() {
  const meta = useStore((s) => s.meta);
  const tab = useStore((s) => s.tab);
  const loading = useStore((s) => s.loading);
  const consoleOpen = useStore((s) => s.consoleOpen);
  const search = useRef<SearchHandle>(null);
  const [dragging, setDragging] = useState(false);

  // Fichero pasado por línea de comandos + arrastrar y soltar.
  useEffect(() => {
    if (!inTauri()) return;
    void api.initialFile().then(async (f) => {
      if (!f) return;
      await useStore.getState().open(f);
      const d = await api.initialDiff();
      if (d) await useStore.getState().openDiff(d);
    });
    const un = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "over" || e.payload.type === "enter") setDragging(true);
      else if (e.payload.type === "leave") setDragging(false);
      else if (e.payload.type === "drop") {
        setDragging(false);
        const p = e.payload.paths[0];
        if (p) void useStore.getState().open(p);
      }
    });
    return () => {
      void un.then((f) => f());
    };
  }, []);

  // Salida de Python y saltos pedidos por scripts (jumpto).
  useEffect(() => {
    if (!inTauri()) return;
    const a = listen<PyOut>("py://out", (e) => useStore.getState().conAppend({ kind: e.payload.err ? "err" : "out", text: e.payload.text }));
    const b = listen<string>("py://jump", (e) => useStore.getState().pyJump(e.payload));
    return () => {
      void a.then((f) => f());
      void b.then((f) => f());
    };
  }, []);

  // Atajos de teclado estilo IDA.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const st = useStore.getState();
      const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement;
      const mod = e.ctrlKey || e.metaKey;
      if (e.key === "Escape" && st.dialog) return void (e.preventDefault(), st.setDialog(null));
      if (mod && e.key.toLowerCase() === "o") return void (e.preventDefault(), pickAndOpen());
      if (!st.meta) return;
      if (mod && (e.key.toLowerCase() === "k" || e.key.toLowerCase() === "f")) return void (e.preventDefault(), search.current?.focus());
      if (mod && (e.key === "`" || e.key === "º" || e.code === "Backquote")) return void (e.preventDefault(), st.toggleConsole());
      if (mod && e.shiftKey && e.key.toLowerCase() === "p") return void (e.preventDefault(), st.toggleConsole());
      if (mod && e.shiftKey && e.key.toLowerCase() === "a") return void (e.preventDefault(), void st.analyzeAll());
      if (mod && e.key.toLowerCase() === "e") return void (e.preventDefault(), st.setDialog({ kind: "export" }));
      if (mod && e.key.toLowerCase() === "g") return void (e.preventDefault(), st.setDialog({ kind: "goto" }));
      if (e.altKey && e.key === "ArrowLeft") return void (e.preventDefault(), st.back());
      if (e.altKey && e.key === "ArrowRight") return void (e.preventDefault(), st.forward());
      if (typing || st.dialog || mod || e.altKey) return;
      const sel = st.selected;
      const line = st.view?.lines.find((l) => l.addr === sel);
      switch (e.key) {
        case "F5":
        case "Tab":
          // Como IDA: F5 / Tab alternan desensamblado ↔ pseudo-C.
          if (st.tab === "pseudo") st.setTab("disasm");
          else if (st.meta) st.setTab("pseudo");
          e.preventDefault();
          break;
        case " ":
          // Como IDA: Espacio alterna desensamblado ↔ grafo de flujo.
          if (st.tab === "disasm" && st.view) st.setGraphMode("cfg");
          else if (st.tab === "graph") st.setTab("disasm");
          else break;
          e.preventDefault();
          break;
        case "g":
        case "G":
          st.setDialog({ kind: "goto" });
          break;
        case "x":
        case "X":
          if (sel) st.setDialog({ kind: "xrefs", addr: line?.target ?? sel });
          break;
        case "n":
        case "N": {
          const addr = line?.target ?? (st.view && sel === st.view.start ? st.view.start : sel);
          if (addr) st.setDialog({ kind: "rename", addr, current: st.inspect?.name ?? "" });
          break;
        }
        case ";":
          if (sel) st.setDialog({ kind: "comment", addr: sel, current: line?.userComment ?? "" });
          break;
        case "Enter":
          if (line?.target) void st.goTo(line.target);
          break;
        case "Escape":
          st.back();
          break;
        case "ArrowDown":
        case "ArrowUp": {
          const lines = st.view?.lines.filter((l) => l.mnemonic) ?? [];
          const i = lines.findIndex((l) => l.addr === sel);
          const n = lines[Math.max(0, Math.min(lines.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))];
          if (n) void st.select(n.addr);
          break;
        }
        default:
          return;
      }
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="h-full flex flex-col">
      <Toolbar onSearch={() => search.current?.focus()} />
      {meta ? (
        <div className="flex-1 flex min-h-0">
          {tab !== "audit" && tab !== "diff" && <Structure />}
          <main className="flex-1 flex flex-col min-w-0 min-h-0">
            {tab === "audit" && <AuditTab />}
            {tab === "diff" && <DiffTab />}
            {tab === "disasm" && <Disasm />}
            {tab === "pseudo" && <PseudoTab />}
            {tab === "graph" && <GraphTab />}
            {tab === "functions" && <FunctionsTab />}
            {tab === "strings" && <StringsTab />}
            {tab === "classes" && <ClassesTab />}
            {tab === "notes" && <NotesTab />}
            {tab === "info" && <InfoTab />}
          </main>
          <Inspector />
        </div>
      ) : (
        <Welcome />
      )}
      {meta && consoleOpen && <Console />}
      {meta && <SearchBar ref={search} />}
      <StatusBar />
      <Dialogs />
      <Toasts />
      {(loading || dragging) && (
        <div className="fixed inset-0 bg-black/55 grid place-items-center z-30">
          <div className="px-6 py-4 rounded-xl bg-panel border border-line text-[14px]">{dragging ? "Suelta el binario para analizarlo" : loading}</div>
        </div>
      )}
    </div>
  );
}

function Welcome() {
  return (
    <div className="flex-1 grid place-items-center">
      <div className="text-center max-w-[560px]">
        <div className="flex justify-center mb-4">
          <Logo size={84} />
        </div>
        <h1 className="text-2xl font-semibold mb-1">Reva</h1>
        <p className="text-mut mb-6">Análisis estático de binarios Mach-O: clases Objective-C, desensamblado ARM64 con objc_msgSend resuelto, strings, referencias cruzadas y exportación.</p>
        <button className="btn-primary text-[14px] px-5 py-2" onClick={() => void pickAndOpen()}>
          Abrir binario…
        </button>
        <p className="text-mut text-xs mt-4">
          o arrástralo a la ventana · <kbd>Ctrl O</kbd>
        </p>
        {!inTauri() && <p className="text-warn text-xs mt-6">Estás viendo la UI en un navegador: abre la app de escritorio para analizar binarios.</p>}
      </div>
    </div>
  );
}
