//! Vistas de grafo: CFG de una función y grafo de llamadas (centrado, por clase o
//! caminos entre dos funciones), ya colocados con `reva-graph`.

use crate::api::{hx, line_dto, parse_addr, LineDto, R};
use crate::session::Session;
use reva_analysis::listing::function_lines;
use reva_analysis::BlockEnd;
use reva_core::Va;
use reva_graph::{layout, Edge, Node, Options};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

/// Métricas de texto de la interfaz (para dimensionar los nodos).
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Metrics {
    pub char_w: f64,
    pub line_h: f64,
}

const MAX_OPS: usize = 64;
const MAX_CMT: usize = 44;

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut o: String = s.chars().take(n.saturating_sub(1)).collect();
    o.push('…');
    o
}

// ===================================================================== CFG

#[derive(Serialize)]
pub struct GBlock {
    pub id: usize,
    pub start: String,
    pub end: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub label: String,
    pub kind: String,
    pub entry: bool,
    /// Sale de la función (ret, tail call, noreturn…).
    pub exit: bool,
    pub lines: Vec<LineDto>,
}

#[derive(Serialize)]
pub struct GEdge {
    pub from: usize,
    pub to: usize,
    /// true · false · jump · fall · switch
    pub kind: &'static str,
    pub back: bool,
    pub points: Vec<(f64, f64)>,
}

#[derive(Serialize)]
pub struct CfgView {
    pub name: String,
    pub start: String,
    pub end: String,
    pub blocks: Vec<GBlock>,
    pub edges: Vec<GEdge>,
    pub width: f64,
    pub height: f64,
    pub crossings: usize,
    pub ms: f64,
}

pub fn cfg(s: &Session, addr: &str, m: Metrics) -> R<CfgView> {
    let t0 = std::time::Instant::now();
    let p = s.p();
    let a = &p.an;
    let va = parse_addr(addr)
        .ok()
        .or_else(|| a.resolve(addr))
        .ok_or_else(|| format!("no existe: {addr}"))?;
    let f = a
        .function_containing(va)
        .ok_or_else(|| format!("{va:#x} no pertenece a ninguna función"))?;
    let mut blocks: Vec<&reva_analysis::Block> = f.blocks.iter().collect();
    blocks.sort_by_key(|b| b.start);
    let index: HashMap<Va, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.start, i))
        .collect();
    // Líneas por bloque.
    let mut per: Vec<Vec<LineDto>> = (0..blocks.len()).map(|_| Vec::new()).collect();
    let mut labels: Vec<Option<String>> = vec![None; blocks.len()];
    for l in function_lines(&p.img, a, f) {
        let Some(bi) = blocks
            .iter()
            .position(|b| l.addr >= b.start && l.addr < b.end)
        else {
            continue;
        };
        if l.addr == blocks.get(bi).map(|b| b.start).unwrap_or(0) {
            if let Some(lb) = &l.label {
                if let Some(x) = labels.get_mut(bi) {
                    *x = Some(lb.clone());
                }
            }
        }
        let mut d = line_dto(s, l);
        d.operands = clip(&d.operands, MAX_OPS);
        d.comment = d.comment.map(|c| clip(&c, MAX_CMT));
        d.user_comment = d.user_comment.map(|c| clip(&c, MAX_CMT));
        if let Some(v) = per.get_mut(bi) {
            v.push(d);
        }
    }
    let nodes: Vec<Node> = per
        .iter()
        .zip(&labels)
        .map(|(ls, lb)| {
            let chars = ls
                .iter()
                .map(|l| {
                    let c = l
                        .user_comment
                        .as_ref()
                        .or(l.comment.as_ref())
                        .map(|c| c.chars().count() + 3)
                        .unwrap_or(0);
                    9 + l.operands.chars().count() + c
                })
                .chain(lb.iter().map(|x| x.chars().count() + 1))
                .max()
                .unwrap_or(10)
                .max(14);
            Node {
                w: chars as f64 * m.char_w + 20.0,
                h: (ls.len() + 1) as f64 * m.line_h + 12.0,
            }
        })
        .collect();
    let mut edges = Vec::new();
    let mut kinds = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        for (k, t) in b.succs.iter().enumerate() {
            let Some(&j) = index.get(t) else { continue };
            edges.push(Edge { from: i, to: j });
            kinds.push(match b.kind {
                BlockEnd::CondJump if b.succs.len() == 2 => {
                    if k == 0 {
                        "true"
                    } else {
                        "false"
                    }
                }
                BlockEnd::JumpTable => "switch",
                BlockEnd::Fallthrough => "fall",
                _ => "jump",
            });
        }
    }
    let entry = index.get(&f.start).copied().unwrap_or(0);
    let opt = Options {
        layer_gap: 2.6 * m.line_h + 10.0,
        node_gap: 3.0 * m.char_w + 14.0,
        ..Options::default()
    };
    let l = layout(&nodes, &edges, &[entry], &opt);
    let out_blocks = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let pl = l.nodes.get(i);
            let nd = nodes.get(i);
            GBlock {
                id: i,
                start: hx(b.start),
                end: hx(b.end),
                x: pl.map(|p| p.x).unwrap_or(0.0),
                y: pl.map(|p| p.y).unwrap_or(0.0),
                w: nd.map(|n| n.w).unwrap_or(0.0),
                h: nd.map(|n| n.h).unwrap_or(0.0),
                label: labels.get(i).cloned().flatten().unwrap_or_else(|| {
                    if b.start == f.start {
                        f.name.clone()
                    } else {
                        format!("loc_{:X}", b.start)
                    }
                }),
                kind: format!("{:?}", b.kind).to_lowercase(),
                entry: b.start == f.start,
                exit: matches!(
                    b.kind,
                    BlockEnd::Return
                        | BlockEnd::TailCall
                        | BlockEnd::NoReturnCall
                        | BlockEnd::Trap
                        | BlockEnd::IndirectJump
                        | BlockEnd::Invalid
                ),
                lines: per.get_mut(i).map(std::mem::take).unwrap_or_default(),
            }
        })
        .collect();
    let out_edges = edges
        .iter()
        .zip(&kinds)
        .zip(&l.edges)
        .map(|((e, k), r)| GEdge {
            from: e.from,
            to: e.to,
            kind: k,
            back: r.back,
            points: r.points.clone(),
        })
        .collect();
    Ok(CfgView {
        name: f.name.clone(),
        start: hx(f.start),
        end: hx(f.end),
        blocks: out_blocks,
        edges: out_edges,
        width: l.width,
        height: l.height,
        crossings: l.crossings,
        ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}

// ============================================================ Grafo de llamadas

#[derive(Debug, Clone, Deserialize)]
pub struct CgRequest {
    /// Función central (o inicio del camino).
    pub center: Option<String>,
    #[serde(default = "one")]
    pub up: usize,
    #[serde(default = "two")]
    pub down: usize,
    #[serde(default)]
    pub imports: bool,
    /// Grafo de una clase ObjC (todas sus implementaciones).
    pub class: Option<String>,
    /// Caminos center → path_to.
    pub path_to: Option<String>,
    #[serde(default = "max_nodes")]
    pub max: usize,
    pub metrics: Metrics,
}

fn one() -> usize {
    1
}
fn two() -> usize {
    2
}
fn max_nodes() -> usize {
    150
}

#[derive(Serialize)]
pub struct CgNode {
    pub id: usize,
    pub addr: String,
    pub label: String,
    /// func · import
    pub kind: &'static str,
    /// center · path · class · other
    pub role: &'static str,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub callers: usize,
    pub callees: usize,
    /// Vecinos que no caben en la vista.
    pub hidden_callers: usize,
    pub hidden_callees: usize,
}

#[derive(Serialize)]
pub struct CgEdge {
    pub from: usize,
    pub to: usize,
    pub back: bool,
    pub on_path: bool,
    pub points: Vec<(f64, f64)>,
}

#[derive(Serialize)]
pub struct CallGraphView {
    pub title: String,
    pub nodes: Vec<CgNode>,
    pub edges: Vec<CgEdge>,
    pub width: f64,
    pub height: f64,
    pub truncated: bool,
    /// Camino más corto (direcciones), si se pidió.
    pub path: Vec<String>,
    pub ms: f64,
}

struct CallGraph {
    callees: HashMap<Va, Vec<Va>>,
    callers: HashMap<Va, Vec<Va>>,
    names: HashMap<Va, String>,
    imports: HashSet<Va>,
}

fn build(s: &Session, with_imports: bool) -> CallGraph {
    let a = &s.p().an;
    let imports: HashSet<Va> = a.stubs.iter().map(|x| x.address).collect();
    let mut names: HashMap<Va, String> = a
        .stubs
        .iter()
        .map(|x| (x.address, x.name.clone()))
        .collect();
    let mut callees: HashMap<Va, Vec<Va>> = HashMap::new();
    let mut callers: HashMap<Va, Vec<Va>> = HashMap::new();
    for f in &a.functions {
        names.insert(f.start, f.name.clone());
        let mut cs: Vec<Va> = f
            .callees
            .iter()
            .copied()
            .filter(|t| *t != f.start || f.callees.contains(&f.start))
            .filter(|t| a.function(*t).is_some() || (with_imports && imports.contains(t)))
            .collect();
        cs.sort_unstable();
        cs.dedup();
        for &c in &cs {
            callers.entry(c).or_default().push(f.start);
        }
        callees.insert(f.start, cs);
    }
    CallGraph {
        callees,
        callers,
        names,
        imports,
    }
}

fn resolve_fn(s: &Session, q: &str) -> R<Va> {
    let a = &s.p().an;
    let va = parse_addr(q)
        .ok()
        .or_else(|| a.resolve(q))
        .ok_or_else(|| format!("no existe: {q}"))?;
    if a.stubs.iter().any(|x| x.address == va) {
        return Ok(va);
    }
    a.function_containing(va)
        .map(|f| f.start)
        .ok_or_else(|| format!("{q} no es una función"))
}

fn bfs(start: &[Va], adj: &HashMap<Va, Vec<Va>>, depth: usize, cap: usize) -> HashMap<Va, usize> {
    let mut d: HashMap<Va, usize> = HashMap::new();
    let mut q = VecDeque::new();
    for &s in start {
        d.insert(s, 0);
        q.push_back(s);
    }
    while let Some(v) = q.pop_front() {
        let dv = d.get(&v).copied().unwrap_or(0);
        if dv >= depth {
            continue;
        }
        for &w in adj.get(&v).map(Vec::as_slice).unwrap_or(&[]) {
            if !d.contains_key(&w) {
                if d.len() >= cap {
                    return d;
                }
                d.insert(w, dv + 1);
                q.push_back(w);
            }
        }
    }
    d
}

pub fn callgraph(s: &Session, req: &CgRequest) -> R<CallGraphView> {
    let t0 = std::time::Instant::now();
    let g = build(s, req.imports);
    let max = req.max.clamp(5, 600);
    let mut set: Vec<Va>;
    let mut roles: HashMap<Va, &'static str> = HashMap::new();
    let roots: Vec<Va>;
    let mut path: Vec<Va> = Vec::new();
    let truncated;
    let title;

    if let Some(cls) = req.class.as_deref().filter(|c| !c.is_empty()) {
        let o = &s.p().objc;
        let mut imps: Vec<Va> = Vec::new();
        for k in o.classes.iter().filter(|k| k.name == cls) {
            imps.extend(
                k.class_methods
                    .iter()
                    .chain(k.instance_methods.iter())
                    .filter_map(|m| m.imp),
            );
        }
        for k in o.categories.iter().filter(|k| k.class_name == cls) {
            imps.extend(
                k.class_methods
                    .iter()
                    .chain(k.instance_methods.iter())
                    .filter_map(|m| m.imp),
            );
        }
        imps.sort_unstable();
        imps.dedup();
        if imps.is_empty() {
            return Err(format!("la clase {cls} no tiene métodos implementados"));
        }
        let own: HashSet<Va> = imps.iter().copied().collect();
        let down = bfs(&imps, &g.callees, req.down.min(4), max);
        let up = bfs(&imps, &g.callers, req.up.min(4), max);
        truncated = down.len() + up.len() >= max;
        let mut all: Vec<Va> = imps.clone();
        all.extend(down.keys().filter(|v| !own.contains(v)));
        all.extend(
            up.keys()
                .filter(|v| !own.contains(v) && !down.contains_key(v)),
        );
        all.truncate(max);
        for v in &imps {
            roles.insert(*v, "class");
        }
        // Raíces: métodos de la clase a los que no llama nadie del conjunto.
        let inset: HashSet<Va> = all.iter().copied().collect();
        roots = imps
            .iter()
            .copied()
            .filter(|v| {
                !g.callers
                    .get(v)
                    .is_some_and(|c| c.iter().any(|x| inset.contains(x) && x != v))
            })
            .collect();
        set = all;
        title = reva_core::t!(
            "Clase {cls}: {} métodos",
            "Class {cls}: {} methods",
            imps.len()
        );
    } else {
        let center = match req.center.as_deref() {
            Some(c) => resolve_fn(s, c)?,
            None => s
                .p()
                .img
                .entry
                .or_else(|| s.p().an.functions.first().map(|f| f.start))
                .ok_or("sin funciones")?,
        };
        if let Some(to) = req.path_to.as_deref().filter(|t| !t.is_empty()) {
            let target = resolve_fn(s, to)?;
            let (from, dest, swapped) = {
                let fwd = bfs(&[center], &g.callees, usize::MAX, usize::MAX);
                if fwd.contains_key(&target) {
                    (center, target, false)
                } else if bfs(&[target], &g.callees, usize::MAX, usize::MAX).contains_key(&center) {
                    (target, center, true)
                } else {
                    return Err(format!(
                        "no hay camino de llamadas entre {} y {}",
                        g.names.get(&center).cloned().unwrap_or_default(),
                        g.names.get(&target).cloned().unwrap_or_default()
                    ));
                }
            };
            let fwd = bfs(&[from], &g.callees, usize::MAX, usize::MAX);
            let bwd = bfs(&[dest], &g.callers, usize::MAX, usize::MAX);
            let mut on: Vec<(usize, Va)> = fwd
                .iter()
                .filter_map(|(v, da)| bwd.get(v).map(|db| (da + db, *v)))
                .collect();
            on.sort_unstable();
            truncated = on.len() > max;
            set = on.into_iter().take(max).map(|x| x.1).collect();
            // Camino más corto por padres (BFS con registro).
            let mut parent: HashMap<Va, Va> = HashMap::new();
            let mut q = VecDeque::from([from]);
            let mut seen: HashSet<Va> = HashSet::from([from]);
            while let Some(v) = q.pop_front() {
                if v == dest {
                    break;
                }
                for &w in g.callees.get(&v).map(Vec::as_slice).unwrap_or(&[]) {
                    if seen.insert(w) {
                        parent.insert(w, v);
                        q.push_back(w);
                    }
                }
            }
            let mut cur = dest;
            path.push(cur);
            while let Some(&p) = parent.get(&cur) {
                path.push(p);
                cur = p;
            }
            path.reverse();
            for v in &path {
                if !set.contains(v) {
                    set.push(*v);
                }
                roles.insert(*v, "path");
            }
            roots = vec![from];
            let name = |v: &Va| g.names.get(v).cloned().unwrap_or_else(|| hx(*v));
            title = reva_core::t!(
                "Caminos {} → {}{}",
                "Paths {} → {}{}",
                name(&from),
                name(&dest),
                if swapped {
                    reva_core::i18n::tr(
                        " (invertido: el destino llama al origen)",
                        " (reversed: the target calls the source)",
                    )
                } else {
                    ""
                }
            );
        } else {
            let down = bfs(&[center], &g.callees, req.down.min(6), max);
            let up = bfs(&[center], &g.callers, req.up.min(6), max);
            let mut trunc = down.len() >= max || up.len() >= max;
            let mut all: Vec<Va> = vec![center];
            let mut d: Vec<(usize, Va)> = down
                .iter()
                .chain(up.iter())
                .filter(|(v, _)| **v != center)
                .map(|(v, k)| (*k, *v))
                .collect();
            d.sort_unstable();
            for (_, v) in d {
                if all.len() >= max {
                    trunc = true;
                    break;
                }
                if !all.contains(&v) {
                    all.push(v);
                }
            }
            truncated = trunc;
            let r: Vec<Va> = up
                .iter()
                .filter(|(_, &k)| k == req.up.min(6) || req.up == 0)
                .map(|(v, _)| *v)
                .collect();
            roots = if r.is_empty() { vec![center] } else { r };
            set = all;
            title = reva_core::t!(
                "Llamadas de {}",
                "Calls of {}",
                g.names.get(&center).cloned().unwrap_or_else(|| hx(center))
            );
        }
        if req.path_to.as_deref().is_none_or(str::is_empty) {
            roles.insert(center, "center");
        }
    }

    // Nodos y aristas inducidas.
    let idx: HashMap<Va, usize> = set.iter().enumerate().map(|(i, v)| (*v, i)).collect();
    let on_path: HashSet<(Va, Va)> = path
        .windows(2)
        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
        .collect();
    let m = req.metrics;
    let label = |v: Va| {
        clip(
            &g.names
                .get(&v)
                .cloned()
                .unwrap_or_else(|| format!("sub_{v:X}")),
            56,
        )
    };
    // Segunda línea: "0x… · ↑a ↓b +c↑ +d↓" (la interfaz pinta el mismo formato).
    let meta = |v: Va| -> String {
        let cs = g.callees.get(&v).map(Vec::as_slice).unwrap_or(&[]);
        let cr = g.callers.get(&v).map(Vec::as_slice).unwrap_or(&[]);
        let hc = cr.iter().filter(|c| !idx.contains_key(c)).count();
        let hd = cs.iter().filter(|c| !idx.contains_key(c)).count();
        let mut s = format!(
            "{} · ↑{} ↓{}",
            if g.imports.contains(&v) {
                "import".to_string()
            } else {
                hx(v)
            },
            cr.len(),
            cs.len()
        );
        if hc > 0 {
            s.push_str(&format!(" +{hc}↑"));
        }
        if hd > 0 {
            s.push_str(&format!(" +{hd}↓"));
        }
        s
    };
    let nodes: Vec<Node> = set
        .iter()
        .map(|&v| {
            let chars = (label(v).chars().count() as f64)
                .max(meta(v).chars().count() as f64 * 0.98 + 1.0)
                .max(16.0);
            Node {
                w: chars * m.char_w + 22.0,
                h: 2.0 * m.line_h + 12.0,
            }
        })
        .collect();
    let mut edges = Vec::new();
    let mut flags = Vec::new();
    for (i, &v) in set.iter().enumerate() {
        for &w in g.callees.get(&v).map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(&j) = idx.get(&w) {
                edges.push(Edge { from: i, to: j });
                flags.push(on_path.contains(&(v, w)));
            }
        }
    }
    let root_idx: Vec<usize> = roots.iter().filter_map(|r| idx.get(r).copied()).collect();
    let opt = Options {
        layer_gap: 3.0 * m.line_h + 16.0,
        node_gap: 2.0 * m.char_w + 14.0,
        ..Options::default()
    };
    let l = layout(&nodes, &edges, &root_idx, &opt);
    let out_nodes = set
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let cs = g.callees.get(&v).map(Vec::as_slice).unwrap_or(&[]);
            let cr = g.callers.get(&v).map(Vec::as_slice).unwrap_or(&[]);
            let pl = l.nodes.get(i);
            let nd = nodes.get(i);
            CgNode {
                id: i,
                addr: hx(v),
                label: label(v),
                kind: if g.imports.contains(&v) {
                    "import"
                } else {
                    "func"
                },
                role: roles.get(&v).copied().unwrap_or("other"),
                x: pl.map(|p| p.x).unwrap_or(0.0),
                y: pl.map(|p| p.y).unwrap_or(0.0),
                w: nd.map(|n| n.w).unwrap_or(0.0),
                h: nd.map(|n| n.h).unwrap_or(0.0),
                callers: cr.len(),
                callees: cs.len(),
                hidden_callers: cr.iter().filter(|c| !idx.contains_key(c)).count(),
                hidden_callees: cs.iter().filter(|c| !idx.contains_key(c)).count(),
            }
        })
        .collect();
    let out_edges = edges
        .iter()
        .zip(&flags)
        .zip(&l.edges)
        .map(|((e, p), r)| CgEdge {
            from: e.from,
            to: e.to,
            back: r.back,
            on_path: *p,
            points: r.points.clone(),
        })
        .collect();
    Ok(CallGraphView {
        title,
        nodes: out_nodes,
        edges: out_edges,
        width: l.width,
        height: l.height,
        truncated,
        path: path.into_iter().map(hx).collect(),
        ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use std::path::PathBuf;

    const M: Metrics = Metrics {
        char_w: 7.2,
        line_h: 16.0,
    };

    fn open(n: &str) -> Session {
        Session::open(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../fixtures")
                .join(n),
            None,
        )
        .unwrap()
    }

    #[test]
    fn cfg_of_flattened_function() {
        let s = open("Audit_arm64");
        let v = cfg(&s, "_flattened", M).unwrap();
        assert_eq!(v.blocks.len(), 11);
        assert_eq!(v.blocks.iter().filter(|b| b.entry).count(), 1);
        assert!(v.edges.iter().any(|e| e.back), "el bucle del despachador");
        assert!(
            v.edges.iter().any(|e| e.kind == "true") && v.edges.iter().any(|e| e.kind == "false")
        );
        let total: usize = v.blocks.iter().map(|b| b.lines.len()).sum();
        let expected: usize = s
            .p()
            .an
            .resolve("_flattened")
            .and_then(|a| s.p().an.function(a))
            .unwrap()
            .blocks
            .iter()
            .map(|b| ((b.end - b.start) / 4) as usize)
            .sum();
        assert_eq!(total, expected, "cada instrucción aparece una vez");
        // Ningún bloque se solapa con otro.
        for a in &v.blocks {
            for b in &v.blocks {
                if a.id < b.id {
                    assert!(
                        a.x + a.w <= b.x + 0.1
                            || b.x + b.w <= a.x + 0.1
                            || a.y + a.h <= b.y + 0.1
                            || b.y + b.h <= a.y + 0.1
                    );
                }
            }
        }
    }

    #[test]
    fn callgraph_centered_class_and_paths() {
        let s = open("Audit_arm64");
        let req = |c: Option<&str>, cls: Option<&str>, to: Option<&str>, imports: bool| CgRequest {
            center: c.map(str::to_string),
            up: 1,
            down: 2,
            imports,
            class: cls.map(str::to_string),
            path_to: to.map(str::to_string),
            max: 150,
            metrics: M,
        };
        let v = callgraph(&s, &req(Some("_main"), None, None, false)).unwrap();
        let names: Vec<&str> = v.nodes.iter().map(|n| n.label.as_str()).collect();
        assert!(
            names.contains(&"_xor_decrypt") && names.contains(&"_thunk_b"),
            "{names:?}"
        );
        assert_eq!(v.nodes.iter().filter(|n| n.role == "center").count(), 1);
        let with_imp = callgraph(&s, &req(Some("_main"), None, None, true)).unwrap();
        assert!(with_imp
            .nodes
            .iter()
            .any(|n| n.kind == "import" && n.label.contains("printf")));

        let c = callgraph(&s, &req(None, Some("SecureStore"), None, true)).unwrap();
        assert_eq!(c.nodes.iter().filter(|n| n.role == "class").count(), 4);
        assert!(c.nodes.iter().any(|n| n.label.contains("CCCrypt")));

        let p = callgraph(&s, &req(Some("_main"), None, Some("_opaque_guard"), false)).unwrap();
        let path: Vec<&str> = p
            .path
            .iter()
            .map(|a| {
                p.nodes
                    .iter()
                    .find(|n| &n.addr == a)
                    .unwrap()
                    .label
                    .as_str()
            })
            .collect();
        assert_eq!(
            path,
            vec!["_main", "_thunk_a", "_thunk_b", "_thunk_c", "_opaque_guard"]
        );
        assert_eq!(p.edges.iter().filter(|e| e.on_path).count(), 4);
        // Al revés también lo encuentra (avisando).
        let r = callgraph(&s, &req(Some("_opaque_guard"), None, Some("_main"), false)).unwrap();
        assert!(r.title.contains("invertido"));
        assert!(callgraph(
            &s,
            &req(Some("_xor_decrypt"), None, Some("_flattened"), false)
        )
        .is_err());
    }

    #[test]
    fn big_interpreter_cfg_and_module_callgraph() {
        let s = open("Graphs_arm64");
        let t = std::time::Instant::now();
        let v = cfg(&s, "_big_interpreter", M).unwrap();
        assert!(t.elapsed().as_millis() < 2000, "{:?}", t.elapsed());
        assert!(v.blocks.len() > 250, "{}", v.blocks.len());
        assert!(v.edges.iter().filter(|e| e.kind == "switch").count() >= 150);
        assert!(
            v.width < v.height * 4.0,
            "no debe quedar una fila interminable: {} x {}",
            v.width,
            v.height
        );
        let mut by_y: HashMap<i64, Vec<(f64, f64)>> = HashMap::new();
        for b in &v.blocks {
            by_y.entry(b.y as i64).or_default().push((b.x, b.x + b.w));
        }
        for row in by_y.values_mut() {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(
                row.windows(2).all(|w| w[0].1 <= w[1].0 + 0.1),
                "bloques solapados"
            );
        }
        // Módulo de red: 60 funciones en 4 capas, con recursión y un ciclo.
        let req = CgRequest {
            center: Some("_main".into()),
            up: 0,
            down: 6,
            imports: false,
            class: None,
            path_to: None,
            max: 300,
            metrics: M,
        };
        let g = callgraph(&s, &req).unwrap();
        assert!(
            g.nodes.iter().all(|n| n.label.starts_with("_net_")
                || ["_sink", "_main", "_big_interpreter"].contains(&n.label.as_str())),
            "{:?}",
            g.nodes.iter().map(|n| &n.label).collect::<Vec<_>>()
        );
        assert!(g.nodes.len() >= 45, "{}", g.nodes.len());
        assert!(
            g.edges.iter().any(|e| e.from == e.to),
            "recursión de net_util_3"
        );
    }
}
