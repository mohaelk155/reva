// Pestaña "Grafo": CFG de la función actual y grafo de llamadas interactivo.
import { MouseEvent as RMouseEvent, ReactNode, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, WheelEvent } from "react";
import { api, CallGraph, CfgView, CgNode, errText, GBlock, Metrics } from "../ipc";
import { useStore } from "../store";
import { useT } from "../i18n";

// ------------------------------------------------------------------ métricas

const FONT_PX = 12;
let metricsCache: Metrics | null = null;

/** Ancho real de carácter de la fuente monoespaciada (el layout lo usa en el backend). */
function useMetrics(): Metrics {
  return useMemo(() => {
    if (metricsCache) return metricsCache;
    const probe = document.createElement("span");
    probe.className = "mono";
    probe.style.cssText = `position:absolute;visibility:hidden;font-size:${FONT_PX}px;white-space:pre`;
    probe.textContent = "M".repeat(100);
    document.body.appendChild(probe);
    const charW = probe.getBoundingClientRect().width / 100 || 7.2;
    probe.remove();
    metricsCache = { charW, lineH: Math.round(FONT_PX * 1.42) };
    return metricsCache;
  }, []);
}

// ------------------------------------------------------------------ lienzo

type Xf = { k: number; x: number; y: number };
const EDGE_COLORS: Record<string, string> = {
  true: "#4cc38a",
  false: "#ef6b6b",
  jump: "#5aa2ff",
  fall: "#7d8697",
  switch: "#b48cff",
  call: "#6b7a99",
  path: "#f0c060",
  hot: "#5aa2ff",
};

function pathD(pts: [number, number][], straight = false): string {
  if (!pts.length) return "";
  let d = `M${pts[0][0]},${pts[0][1]}`;
  for (let i = 1; i < pts.length; i++) {
    const [x0, y0] = pts[i - 1];
    const [x1, y1] = pts[i];
    if (straight || Math.abs(x1 - x0) < 0.5) d += ` L${x1},${y1}`;
    else {
      const dy = (y1 - y0) / 2;
      d += ` C${x0},${y0 + dy} ${x1},${y1 - dy} ${x1},${y1}`;
    }
  }
  return d;
}

/**
 * Lienzo con zoom (rueda, alrededor del cursor) y desplazamiento (arrastrar).
 * `focus` = punto del grafo que se centra al cambiar `fitKey`.
 */
function Canvas(props: {
  width: number;
  height: number;
  fitKey: string;
  focus?: { x: number; y: number } | null;
  reveal?: { x: number; y: number; w: number; h: number } | null;
  children: (xf: Xf, view: { x0: number; y0: number; x1: number; y1: number }) => ReactNode;
  onBackground?: () => void;
  /** Rectángulos para el minimapa. */
  boxes?: { x: number; y: number; w: number; h: number; c?: string }[];
}) {
  const t = useT();
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 800, h: 600 });
  const [xf, setXf] = useState<Xf>({ k: 1, x: 0, y: 0 });
  const drag = useRef<{ x: number; y: number; ox: number; oy: number; moved: boolean } | null>(null);
  const moved = useRef(false);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setSize({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, []);

  const fit = useCallback(() => {
    const k = Math.min(1.2, (size.w - 40) / Math.max(1, props.width), (size.h - 40) / Math.max(1, props.height));
    setXf({ k, x: (size.w - props.width * k) / 2, y: Math.max(16, (size.h - props.height * k) / 2) });
  }, [size, props.width, props.height]);

  // Nuevo grafo: si cabe razonablemente, ajustar; si no, 100 % centrado en el foco.
  useEffect(() => {
    const kFit = Math.min((size.w - 40) / Math.max(1, props.width), (size.h - 40) / Math.max(1, props.height));
    if (kFit >= 0.8 || !props.focus) fit();
    else setXf({ k: 0.9, x: size.w / 2 - props.focus.x * 0.9, y: 30 - props.focus.y * 0.9 });
  }, [props.fitKey, size.w > 0]); // eslint-disable-line react-hooks/exhaustive-deps

  // Lleva a la vista un rectángulo (p. ej. el bloque de la dirección seleccionada).
  useEffect(() => {
    const r = props.reveal;
    if (!r) return;
    setXf((t) => {
      const sx = r.x * t.k + t.x;
      const sy = r.y * t.k + t.y;
      const inside = sx >= 0 && sy >= 0 && sx + r.w * t.k <= size.w && sy + Math.min(r.h, 200) * t.k <= size.h;
      if (inside) return t;
      return { k: t.k, x: size.w / 2 - (r.x + r.w / 2) * t.k, y: size.h / 3 - r.y * t.k };
    });
  }, [props.reveal?.x, props.reveal?.y]); // eslint-disable-line react-hooks/exhaustive-deps

  const onWheel = (e: WheelEvent) => {
    const rect = box.current!.getBoundingClientRect();
    const mx = e.clientX - rect.left;
    const my = e.clientY - rect.top;
    if (e.ctrlKey || e.metaKey || !e.shiftKey) {
      const f = Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0015));
      setXf((t) => {
        const k = Math.min(3, Math.max(0.05, t.k * f));
        return { k, x: mx - ((mx - t.x) / t.k) * k, y: my - ((my - t.y) / t.k) * k };
      });
    } else setXf((t) => ({ ...t, x: t.x - e.deltaY }));
  };
  const onDown = (e: RMouseEvent) => {
    if (e.button !== 0 && e.button !== 1) return;
    drag.current = { x: e.clientX, y: e.clientY, ox: xf.x, oy: xf.y, moved: false };
    moved.current = false;
  };
  const onMove = (e: RMouseEvent) => {
    const d = drag.current;
    if (!d) return;
    const dx = e.clientX - d.x;
    const dy = e.clientY - d.y;
    if (!d.moved && Math.abs(dx) + Math.abs(dy) < 4) return;
    d.moved = true;
    moved.current = true;
    setXf((t) => ({ ...t, x: d.ox + dx, y: d.oy + dy }));
  };
  const onUp = () => {
    drag.current = null;
  };

  const view = { x0: -xf.x / xf.k, y0: -xf.y / xf.k, x1: (size.w - xf.x) / xf.k, y1: (size.h - xf.y) / xf.k };
  return (
    <div
      ref={box}
      className={`relative flex-1 overflow-hidden bg-[#0c0f15] ${drag.current?.moved ? "cursor-grabbing" : "cursor-grab"}`}
      onWheel={onWheel}
      onMouseDown={onDown}
      onMouseMove={onMove}
      onMouseUp={onUp}
      onMouseLeave={onUp}
      onClickCapture={(e) => {
        if (moved.current) {
          e.stopPropagation();
          moved.current = false;
        }
      }}
      onClick={() => props.onBackground?.()}
      data-testid="graph-canvas"
    >
      <svg width={size.w} height={size.h} className="block select-none">
        <defs>
          {Object.entries(EDGE_COLORS).map(([k, c]) => (
            <marker key={k} id={`arr-${k}`} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M0,0 L10,5 L0,10 z" fill={c} />
            </marker>
          ))}
          <pattern id="dots" width="24" height="24" patternUnits="userSpaceOnUse">
            <circle cx="1" cy="1" r="1" fill="#1a2030" />
          </pattern>
        </defs>
        <rect width={size.w} height={size.h} fill="url(#dots)" />
        <g transform={`translate(${xf.x},${xf.y}) scale(${xf.k})`}>{props.children(xf, view)}</g>
      </svg>
      <div className="absolute right-3 bottom-3 flex gap-1 items-center" onClick={(e) => e.stopPropagation()} onMouseDown={(e) => e.stopPropagation()}>
        <span className="text-[11px] text-mut mono mr-1">{Math.round(xf.k * 100)}%</span>
        <button className="btn !px-2" onClick={() => setXf((t) => ({ ...t, k: Math.max(0.05, t.k / 1.25) }))} title={t("graph.zoomOut")}>
          −
        </button>
        <button className="btn !px-2" onClick={() => setXf((t) => ({ ...t, k: Math.min(3, t.k * 1.25) }))} title={t("graph.zoomIn")}>
          +
        </button>
        <button className="btn" onClick={fit} title={t("graph.fitTitle")}>
          {t("graph.fit")}
        </button>
        <button
          className="btn"
          onClick={() => (props.focus ? setXf({ k: 1, x: size.w / 2 - props.focus.x, y: 30 - props.focus.y }) : setXf((t) => ({ ...t, k: 1 })))}
          title="100 %"
        >
          1:1
        </button>
      </div>
      <Minimap w={props.width} h={props.height} xf={xf} size={size} boxes={props.boxes ?? []} onJump={(gx, gy) => setXf((t) => ({ ...t, x: size.w / 2 - gx * t.k, y: size.h / 2 - gy * t.k }))} />
    </div>
  );
}

function Minimap({ w, h, xf, size, boxes, onJump }: { w: number; h: number; xf: Xf; size: { w: number; h: number }; boxes: { x: number; y: number; w: number; h: number; c?: string }[]; onJump: (x: number, y: number) => void }) {
  const W = 150;
  const s = W / Math.max(w, 1);
  const H = Math.min(150, h * s);
  const sc = Math.min(s, H / Math.max(h, 1));
  if (w * xf.k <= size.w && h * xf.k <= size.h) return null;
  const vx = (-xf.x / xf.k) * sc;
  const vy = (-xf.y / xf.k) * sc;
  return (
    <div
      className="absolute left-3 bottom-3 border border-line bg-[#0a0d13]/90 rounded"
      style={{ width: w * sc + 2, height: h * sc + 2 }}
      onMouseDown={(e) => e.stopPropagation()}
      onClick={(e) => {
        e.stopPropagation();
        const r = e.currentTarget.getBoundingClientRect();
        onJump((e.clientX - r.left) / sc, (e.clientY - r.top) / sc);
      }}
    >
      <svg width={w * sc} height={h * sc} className="absolute left-0 top-0">
        {boxes.map((b, i) => (
          <rect key={i} x={b.x * sc} y={b.y * sc} width={Math.max(1, b.w * sc)} height={Math.max(1, b.h * sc)} fill={b.c ?? "#33405a"} />
        ))}
      </svg>
      <div className="absolute border border-acc/80 bg-acc/10" style={{ left: vx, top: vy, width: (size.w / xf.k) * sc, height: (size.h / xf.k) * sc }} />
    </div>
  );
}

// ------------------------------------------------------------------ pestaña

export function GraphTab() {
  const t = useT();
  const mode = useStore((s) => s.graphMode);
  const setMode = useStore((s) => s.setGraphMode);
  return (
    <div className="flex-1 flex flex-col min-h-0" data-testid="graph-tab">
      <div className="flex items-center gap-1 px-3 py-1.5 border-b border-line bg-panel text-[12.5px] shrink-0 whitespace-nowrap overflow-x-auto">
        <button className={`px-2.5 py-1 rounded ${mode === "cfg" ? "bg-[#1c2740] text-white" : "text-mut hover:text-fg"}`} onClick={() => setMode("cfg")} title={t("graph.cfgTitle")}>
          {t("graph.cfg")}
        </button>
        <button className={`px-2.5 py-1 rounded ${mode === "calls" ? "bg-[#1c2740] text-white" : "text-mut hover:text-fg"}`} onClick={() => setMode("calls")} data-testid="mode-calls">
          {t("graph.calls")}
        </button>
        <div className="w-px h-5 bg-line mx-2" />
        {mode === "cfg" ? <CfgLegend /> : <CallControls />}
      </div>
      {mode === "cfg" ? <CfgPane /> : <CallPane />}
    </div>
  );
}

function CfgLegend() {
  const t = useT();
  const items: [string, string][] = [
    ["true", t("graph.taken")],
    ["false", t("graph.notTaken")],
    ["jump", t("graph.uncond")],
    ["switch", "switch"],
  ];
  return (
    <div className="flex items-center gap-3 text-[11.5px] text-mut">
      {items.map(([k, t]) => (
        <span key={k} className="flex items-center gap-1">
          <span className="inline-block w-4 h-[2px]" style={{ background: EDGE_COLORS[k] }} /> {t}
        </span>
      ))}
      <span className="text-[#5d6679]">{t("graph.cfgHelp")}</span>
    </div>
  );
}

// ------------------------------------------------------------------ CFG

function CfgPane() {
  const t = useT();
  const view = useStore((s) => s.view);
  const rev = useStore((s) => s.rev);
  const selected = useStore((s) => s.selected);
  const select = useStore((s) => s.select);
  const goTo = useStore((s) => s.goTo);
  const toast = useStore((s) => s.toast);
  const m = useMetrics();
  const [g, setG] = useState<CfgView | null>(null);
  const [hover, setHover] = useState<number | null>(null);

  useEffect(() => {
    if (!view) return;
    let live = true;
    api
      .getCfg(view.start, m)
      .then((r) => live && setG(r))
      .catch((e) => toast(errText(e), true));
    return () => {
      live = false;
    };
  }, [view?.start, rev]); // eslint-disable-line react-hooks/exhaustive-deps

  const selBlock = useMemo(() => {
    if (!g || !selected) return null;
    const a = BigInt(selected);
    return g.blocks.find((b) => a >= BigInt(b.start) && a < BigInt(b.end)) ?? null;
  }, [g, selected]);

  if (!view) return <div className="flex-1 grid place-items-center text-mut">{t("common.selectFunction")}</div>;
  if (!g || g.start !== view.start) return <div className="flex-1 grid place-items-center text-mut">{t("graph.computing")}</div>;
  const entry = g.blocks.find((b) => b.entry);
  const lh = m.lineH;
  const cw = m.charW;
  return (
    <>
      <div className="px-3 py-1 text-[11.5px] text-mut border-b border-line shrink-0 flex gap-3">
        <span className="mono text-fg">{g.name}</span>
        <span>
          {t("graph.cfgStats", { b: g.blocks.length, e: g.edges.length, l: g.edges.filter((e) => e.back).length, ms: g.ms.toFixed(0) })}
        </span>
      </div>
      <Canvas width={g.width} height={g.height} fitKey={g.start + g.blocks.length} focus={entry ? { x: entry.x + entry.w / 2, y: entry.y } : null} reveal={selBlock && { x: selBlock.x, y: selBlock.y, w: selBlock.w, h: selBlock.h }}
        boxes={g.blocks.map((b) => ({ x: b.x, y: b.y, w: b.w, h: b.h, c: b.entry ? "#2f7a55" : b.exit ? "#7a3a3a" : b.id === selBlock?.id ? "#5aa2ff" : undefined }))}
      >
        {(xf, vp) => {
          const lod = xf.k < 0.42;
          const vis = (b: GBlock) => b.x + b.w >= vp.x0 && b.x <= vp.x1 && b.y + b.h >= vp.y0 && b.y <= vp.y1;
          return (
            <>
              {g.edges.map((e, i) => {
                const hot = hover !== null && (e.from === hover || e.to === hover);
                const c = e.kind;
                return (
                  <path
                    key={i}
                    d={pathD(e.points, e.points.length === 4 && e.from === e.to)}
                    fill="none"
                    stroke={EDGE_COLORS[c]}
                    strokeWidth={(hot ? 2.6 : 1.4) / Math.max(xf.k, 0.5)}
                    strokeOpacity={hover !== null && !hot ? 0.25 : 0.95}
                    strokeDasharray={e.back ? "6 4" : undefined}
                    markerEnd={`url(#arr-${c})`}
                  />
                );
              })}
              {g.blocks.filter(vis).map((b) => {
                const isSel = selBlock?.id === b.id;
                return (
                  <g key={b.id} transform={`translate(${b.x},${b.y})`} onMouseEnter={() => setHover(b.id)} onMouseLeave={() => setHover(null)} data-block={b.start}>
                    <rect
                      width={b.w}
                      height={b.h}
                      rx={4}
                      fill={isSel ? "#162238" : "#131821"}
                      stroke={b.entry ? "#4cc38a" : b.exit ? "#b65c5c" : isSel ? "#5aa2ff" : "#2b3446"}
                      strokeWidth={b.entry || b.exit || isSel ? 1.6 : 1}
                    />
                    <rect width={b.w} height={lh + 4} rx={4} fill={b.entry ? "#173225" : "#1a2130"} />
                    {!lod && (
                      <text x={10} y={lh - 1} className="mono" fontSize={FONT_PX} fill={b.entry ? "#7fe0ad" : "#8fb6ff"} fontWeight={600} onClick={(e) => (e.stopPropagation(), void select(b.start))}>
                        {b.label}:
                      </text>
                    )}
                    {!lod &&
                      b.lines.map((l, i) => {
                        const y = (i + 1) * lh + 8;
                        const sel = l.addr === selected;
                        const cmt = l.userComment ?? l.comment;
                        const opX = 10 + 9 * cw;
                        return (
                          <g
                            key={l.addr}
                            onClick={(e) => {
                              e.stopPropagation();
                              void select(l.addr);
                            }}
                            onDoubleClick={(e) => {
                              e.stopPropagation();
                              if (l.target) void goTo(l.target);
                            }}
                            className="cursor-pointer"
                          >
                            <rect x={2} y={y - 1} width={b.w - 4} height={lh} fill={sel ? "#2a3d63" : "transparent"} rx={2} />
                            <text y={y + lh - 4} className="mono" fontSize={FONT_PX} style={{ whiteSpace: "pre" }}>
                              <tspan x={10} fill="#d08bf2">
                                {l.mnemonic}
                              </tspan>
                              <tspan x={opX} fill={l.target ? "#8fb6ff" : "#d6dbe4"}>
                                {l.operands}
                              </tspan>
                              {cmt && (
                                <tspan x={opX + (l.operands.length + 2) * cw} fill={l.userComment ? "#e8d07d" : "#6fbf8a"}>
                                  ; {cmt}
                                </tspan>
                              )}
                            </text>
                          </g>
                        );
                      })}
                  </g>
                );
              })}
            </>
          );
        }}
      </Canvas>
    </>
  );
}

// ------------------------------------------------------------------ llamadas

function CallControls() {
  const t = useT();
  const cg = useStore((s) => s.cg);
  const setCg = useStore((s) => s.setCg);
  const view = useStore((s) => s.view);
  const tree = useStore((s) => s.tree);
  const [to, setTo] = useState(cg.path_to ?? "");
  const [center, setCenter] = useState(cg.center ?? "");
  useEffect(() => setTo(cg.path_to ?? ""), [cg.path_to]);
  useEffect(() => setCenter(cg.center ?? ""), [cg.center]);
  const classes = useMemo(() => [...new Set((tree?.classes ?? []).filter((c) => !c.isCategory && c.methods.length).map((c) => c.name))].sort(), [tree]);
  const depth = (v: number, on: (n: number) => void, title: string, label: string) => (
    <label className="flex items-center gap-1 text-mut" title={title}>
      {label}
      <select className="input !py-0.5 !px-1" value={v} onChange={(e) => on(Number(e.target.value))}>
        {[0, 1, 2, 3, 4, 5].map((n) => (
          <option key={n} value={n}>
            {n}
          </option>
        ))}
      </select>
    </label>
  );
  return (
    <div className="flex items-center gap-2 flex-wrap text-[12px]">
      <form
        className="flex items-center gap-1"
        onSubmit={(e) => {
          e.preventDefault();
          setCg({ center: center || null, class: null });
        }}
      >
        <span className="text-mut">{t("graph.center")}</span>
        <input className="input !py-0.5 w-[180px] mono text-[11.5px]" value={center} placeholder={view?.name ?? t("graph.centerPh")} onChange={(e) => setCenter(e.target.value)} data-testid="cg-center" />
      </form>
      <button className="btn" onClick={() => setCg({ center: view?.start ?? null, class: null, path_to: null })} title={t("graph.currentTitle")}>
        {t("graph.current")}
      </button>
      {depth(cg.up, (n) => setCg({ up: n }), t("graph.upLevels"), "↑")}
      {depth(cg.down, (n) => setCg({ down: n }), t("graph.downLevels"), "↓")}
      <label className="flex items-center gap-1 text-mut">
        <input type="checkbox" checked={cg.imports} onChange={(e) => setCg({ imports: e.target.checked })} /> imports
      </label>
      <select className="input !py-0.5 !px-1 max-w-[170px]" value={cg.class ?? ""} onChange={(e) => setCg({ class: e.target.value || null, path_to: null })} title={t("graph.classTitle")} data-testid="cg-class">
        <option value="">{t("graph.classOpt")}</option>
        {classes.map((c) => (
          <option key={c} value={c}>
            {c}
          </option>
        ))}
      </select>
      <form
        className="flex items-center gap-1"
        onSubmit={(e) => {
          e.preventDefault();
          setCg({ path_to: to || null, class: null });
        }}
      >
        <span className="text-mut">{t("graph.pathTo")}</span>
        <input className="input !py-0.5 w-[150px] mono text-[11.5px]" value={to} placeholder={t("graph.target")} onChange={(e) => setTo(e.target.value)} data-testid="cg-path" />
        {cg.path_to && (
          <button type="button" className="btn !px-1.5" onClick={() => setCg({ path_to: null })} title={t("graph.clearPath")}>
            ✕
          </button>
        )}
      </form>
      <select className="input !py-0.5 !px-1" value={cg.max} onChange={(e) => setCg({ max: Number(e.target.value) })} title={t("graph.maxNodes")}>
        {[50, 150, 300, 600].map((n) => (
          <option key={n} value={n}>
            ≤{n}
          </option>
        ))}
      </select>
    </div>
  );
}

function CallPane() {
  const t = useT();
  const cg = useStore((s) => s.cg);
  const setCg = useStore((s) => s.setCg);
  const view = useStore((s) => s.view);
  const rev = useStore((s) => s.rev);
  const select = useStore((s) => s.select);
  const selected = useStore((s) => s.selected);
  const goTo = useStore((s) => s.goTo);
  const m = useMetrics();
  const [g, setG] = useState<CallGraph | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const [pick, setPick] = useState<CgNode | null>(null);
  const req = { ...cg, center: cg.center ?? view?.start ?? null };

  useEffect(() => {
    let live = true;
    setErr(null);
    api
      .getCallgraph(req, m)
      .then((r) => {
        if (!live) return;
        setG(r);
        setPick(null);
      })
      .catch((e) => live && setErr(errText(e)));
    return () => {
      live = false;
    };
  }, [JSON.stringify(req), rev]); // eslint-disable-line react-hooks/exhaustive-deps

  if (err) return <div className="flex-1 grid place-items-center text-[#ff8080] text-[13px] px-8 text-center">{err}</div>;
  if (!g) return <div className="flex-1 grid place-items-center text-mut">{t("graph.computing")}</div>;
  const focusNode = g.nodes.find((n) => n.role === "center") ?? (g.path.length ? g.nodes.find((n) => n.addr === g.path[0]) : undefined);
  const neighbors = new Set<number>();
  if (hover !== null) for (const e of g.edges) if (e.from === hover || e.to === hover) (neighbors.add(e.from), neighbors.add(e.to));
  const lh = m.lineH;
  const style = (n: CgNode) => {
    if (n.role === "center") return { fill: "#1c2a48", stroke: "#5aa2ff", text: "#ffffff" };
    if (n.role === "path") return { fill: "#2c2716", stroke: "#f0c060", text: "#ffe7a8" };
    if (n.role === "class") return { fill: "#221c38", stroke: "#9d7cff", text: "#e3dbff" };
    if (n.kind === "import") return { fill: "#14171d", stroke: "#3a4150", text: "#9aa3b5" };
    return { fill: "#151a24", stroke: "#2f3a4f", text: "#d6dbe4" };
  };
  return (
    <>
      <div className="px-3 py-1 text-[11.5px] text-mut border-b border-line shrink-0 flex gap-3 items-center whitespace-nowrap overflow-hidden">
        <span className="text-fg truncate">{g.title}</span>
        <span>
          {t("graph.stats", { n: g.nodes.length, e: g.edges.length, ms: g.ms.toFixed(0) })}
        </span>
        {g.truncated && <span className="text-warn">{t("graph.truncated")}</span>}
        {g.path.length > 0 && <span className="text-[#f0c060]">{t("graph.shortest", { n: g.path.length - 1 })}</span>}
        <span className="ml-auto text-[#5d6679] truncate">{t("graph.help")}</span>
      </div>
      <div className="flex-1 flex min-h-0 relative">
        <Canvas width={g.width} height={g.height} fitKey={g.title + g.nodes.length + g.edges.length} focus={focusNode ? { x: focusNode.x + focusNode.w / 2, y: focusNode.y } : null} onBackground={() => setPick(null)}
          boxes={g.nodes.map((n) => ({ x: n.x, y: n.y, w: n.w, h: n.h, c: n.role === "center" ? "#5aa2ff" : n.role === "path" ? "#f0c060" : n.role === "class" ? "#9d7cff" : undefined }))}
        >
          {(xf) => (
            <>
              {g.edges.map((e, i) => {
                const hot = hover !== null && (e.from === hover || e.to === hover);
                const c = e.on_path ? "path" : hot ? "hot" : "call";
                return (
                  <path
                    key={i}
                    d={pathD(e.points)}
                    fill="none"
                    stroke={EDGE_COLORS[c]}
                    strokeWidth={(e.on_path ? 2.8 : hot ? 2.4 : 1.2) / Math.max(xf.k, 0.5)}
                    strokeOpacity={hover !== null && !hot && !e.on_path ? 0.18 : 0.9}
                    strokeDasharray={e.back ? "6 4" : undefined}
                    markerEnd={`url(#arr-${c})`}
                  />
                );
              })}
              {g.nodes.map((n) => {
                const st = style(n);
                const dim = hover !== null && hover !== n.id && !neighbors.has(n.id);
                const sel = selected === n.addr;
                return (
                  <g
                    key={n.id}
                    transform={`translate(${n.x},${n.y})`}
                    opacity={dim ? 0.35 : 1}
                    onMouseEnter={() => setHover(n.id)}
                    onMouseLeave={() => setHover(null)}
                    onClick={(e) => {
                      e.stopPropagation();
                      setPick(n);
                      void select(n.addr);
                    }}
                    onDoubleClick={(e) => {
                      e.stopPropagation();
                      if (n.kind === "func") setCg({ center: n.addr, class: null, path_to: null });
                    }}
                    className="cursor-pointer"
                    data-node={n.label}
                  >
                    <rect width={n.w} height={n.h} rx={7} fill={st.fill} stroke={sel ? "#ffffff" : st.stroke} strokeWidth={sel ? 2 : 1.3} strokeDasharray={n.kind === "import" ? "4 3" : undefined} />
                    {xf.k > 0.3 && (
                      <>
                        <text x={11} y={lh + 2} className="mono" fontSize={FONT_PX} fill={st.text} fontWeight={n.role === "other" ? 400 : 600}>
                          {n.label}
                        </text>
                        <text x={11} y={2 * lh + 3} className="mono" fontSize={10.5} fill="#6f7a8f">
                          {n.kind === "import" ? "import" : n.addr} · ↑{n.callers} ↓{n.callees}
                          {n.hidden_callers > 0 && <tspan fill="#c9a24c">{` +${n.hidden_callers}↑`}</tspan>}
                          {n.hidden_callees > 0 && <tspan fill="#c9a24c">{` +${n.hidden_callees}↓`}</tspan>}
                        </text>
                      </>
                    )}
                  </g>
                );
              })}
            </>
          )}
        </Canvas>
        {pick && (
          <div className="absolute left-3 top-3 rounded-lg border border-line bg-panel/95 px-3 py-2 text-[12px] shadow-lg max-w-[360px]" onMouseDown={(e) => e.stopPropagation()}>
            <div className="mono text-fg break-all">{pick.label}</div>
            <div className="text-mut mono text-[11px]">
              {pick.addr} · {t("graph.pickStats", { c: pick.callers, e: pick.callees })}
            </div>
            <div className="flex gap-1.5 mt-2 flex-wrap">
              <button className="btn" onClick={() => void goTo(pick.addr)}>
                {t("graph.disasm")}
              </button>
              {pick.kind === "func" && (
                <>
                  <button className="btn" onClick={() => setCg({ center: pick.addr, class: null, path_to: null })}>
                    {t("graph.centerBtn")}
                  </button>
                  <button
                    className="btn"
                    onClick={() => void goTo(pick.addr).then(() => useStore.getState().setGraphMode("cfg"))}
                  >
                    {t("graph.viewCfg")}
                  </button>
                  <button className="btn" onClick={() => setCg({ path_to: pick.addr, class: null, center: cg.center ?? view?.start ?? null })} title={t("graph.pathHereTitle")}>
                    {t("graph.pathHere")}
                  </button>
                </>
              )}
            </div>
          </div>
        )}
      </div>
    </>
  );
}
