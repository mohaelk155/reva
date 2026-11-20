//! Grafo de llamadas y trazas sobre una sesión nativa.

use crate::Outcome;
use reva_analysis::listing::function_lines;
use reva_analysis::{Function, XrefKind};
use reva_core::evidence::{Coverage, Limitation, Location, RelationshipCoverage, Status};
use reva_core::Va;
use reva_engine::Session;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

const CALL_KINDS: &[XrefKind] = &[XrefKind::Call, XrefKind::TailCall, XrefKind::ObjcMsgSend];

/// Nodo: función local (por inicio) o import (stub).
pub fn node_name(s: &Session, va: Va) -> String {
    let a = &s.p().an;
    a.display_name(va)
        .map(str::to_string)
        .or_else(|| a.function(va).map(|f| f.name.clone()))
        .unwrap_or_else(|| format!("sub_{va:X}"))
}

fn is_stub(s: &Session, va: Va) -> bool {
    s.p().an.stubs.iter().any(|x| x.address == va)
}

/// Llamadas salientes de una función: (destino, sitio, tipo).
pub fn callees(s: &Session, f: &Function) -> Vec<(Va, Va, &'static str)> {
    let a = &s.p().an;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for x in a.xrefs_from_range(f.start, f.end) {
        if !CALL_KINDS.contains(&x.kind) || !f.contains(x.from) {
            continue;
        }
        let tgt = a.function(x.to).map(|g| g.start).unwrap_or(x.to);
        if seen.insert((tgt, x.from)) {
            out.push((
                tgt,
                x.from,
                if x.kind == XrefKind::ObjcMsgSend {
                    "objc_msgsend"
                } else if x.kind == XrefKind::TailCall {
                    "tail_call"
                } else {
                    "call"
                },
            ));
        }
    }
    out
}

/// Llamantes de una dirección: (función llamante, sitio).
pub fn callers(s: &Session, target: Va) -> Vec<(Va, Va)> {
    let a = &s.p().an;
    let mut out = Vec::new();
    for x in a.xrefs_to(target) {
        if CALL_KINDS.contains(&x.kind) {
            if let Some(f) = a.function_containing(x.from) {
                out.push((f.start, x.from));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Saltos/llamadas indirectas no resueltas de una función.
pub fn unresolved_indirect(s: &Session, f: &Function) -> Vec<Va> {
    let p = s.p();
    let a = &p.an;
    function_lines(&p.img, a, f)
        .into_iter()
        .filter(|l| {
            let m = l.mnemonic.as_str();
            let arm = matches!(m, "blr" | "blraa" | "blrab" | "blraaz" | "blrabz")
                || (matches!(m, "br" | "braa" | "brab" | "braaz" | "brabz")
                    && f.jump_tables.iter().all(|j| j.branch != l.addr));
            let x86 = (m == "call" || m == "jmp")
                && l.target.is_none()
                && !l.operands.trim_start().starts_with("0x");
            (arm || x86)
                && !a.indirect_names.contains_key(&l.addr)
                && a.msgsend_at(l.addr).is_none()
        })
        .map(|l| l.addr)
        .collect()
}

fn resolve(s: &Session, t: &str) -> Result<Va, String> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).map_err(|_| format!("dirección inválida: {t}"));
    }
    s.p().an.resolve(t).ok_or_else(|| format!("no existe: {t}"))
}

pub fn resolve_function(s: &Session, t: &str) -> Result<Va, String> {
    let va = resolve(s, t)?;
    let a = &s.p().an;
    if let Some(f) = a.function_containing(va) {
        return Ok(f.start);
    }
    if is_stub(s, va) {
        return Ok(va);
    }
    Err(format!("{t} ({va:#x}) no es una función ni un import"))
}

/// Grafo de llamadas (todo el binario o alrededor de `root`).
pub fn call_graph(
    s: &Session,
    root: Option<&str>,
    depth: usize,
    direction: &str,
    max_nodes: usize,
) -> Result<Outcome, String> {
    let a = &s.p().an;
    let mut nodes: BTreeMap<Va, usize> = BTreeMap::new();
    let mut edges: Vec<Value> = Vec::new();
    let mut indirect_total = 0usize;
    let mut truncated = false;
    let mut locs = Vec::new();
    let visit = |va: Va, d: usize, nodes: &mut BTreeMap<Va, usize>| -> bool {
        if nodes.len() >= max_nodes && !nodes.contains_key(&va) {
            return false;
        }
        nodes.entry(va).or_insert(d);
        true
    };
    match root {
        None => {
            for f in &a.functions {
                if !visit(f.start, 0, &mut nodes) {
                    truncated = true;
                    break;
                }
                indirect_total += unresolved_indirect(s, f).len();
                for (t, site, k) in callees(s, f) {
                    if visit(t, 0, &mut nodes) {
                        edges.push(json!({ "from": format!("{:#x}", f.start), "to": format!("{t:#x}"), "site": format!("{site:#x}"), "kind": k }));
                    } else {
                        truncated = true;
                    }
                }
            }
        }
        Some(r) => {
            let start = resolve_function(s, r)?;
            visit(start, 0, &mut nodes);
            let mut q = VecDeque::from([(start, 0usize)]);
            let mut seen = BTreeSet::from([start]);
            while let Some((va, d)) = q.pop_front() {
                if d >= depth {
                    continue;
                }
                if direction != "callers" {
                    if let Some(f) = a.function(va) {
                        indirect_total += unresolved_indirect(s, f).len();
                        for (t, site, k) in callees(s, f) {
                            if !visit(t, d + 1, &mut nodes) {
                                truncated = true;
                                continue;
                            }
                            edges.push(json!({ "from": format!("{va:#x}"), "to": format!("{t:#x}"), "site": format!("{site:#x}"), "kind": k }));
                            if seen.insert(t) {
                                q.push_back((t, d + 1));
                            }
                        }
                    }
                }
                if direction != "callees" {
                    for (c, site) in callers(s, va) {
                        if !visit(c, d + 1, &mut nodes) {
                            truncated = true;
                            continue;
                        }
                        edges.push(json!({ "from": format!("{c:#x}"), "to": format!("{va:#x}"), "site": format!("{site:#x}"), "kind": "call" }));
                        if seen.insert(c) {
                            q.push_back((c, d + 1));
                        }
                    }
                }
            }
            locs.push(
                Location::addr(start)
                    .function(node_name(s, start))
                    .fact("raíz del grafo"),
            );
        }
    }
    edges.sort_by_key(Value::to_string);
    edges.dedup();
    let nodes_v: Vec<Value> = nodes.iter().map(|(va, d)| json!({ "id": format!("{va:#x}"), "name": node_name(s, *va), "kind": if is_stub(s, *va) { "import" } else { "function" }, "depth": d })).collect();
    let mut lim = Vec::new();
    if indirect_total > 0 {
        lim.push(Limitation::new(
            "unresolved_indirect_calls",
            format!(
                "{indirect_total} llamadas/saltos indirectos sin resolver: pueden faltar aristas"
            ),
        ));
    }
    if truncated {
        lim.push(Limitation::new(
            "truncated",
            format!("límite de {max_nodes} nodos alcanzado"),
        ));
    }
    let callee_status = if indirect_total == 0 && !truncated {
        Status::Complete
    } else {
        Status::Partial
    };
    let rel = RelationshipCoverage {
        callers: if truncated {
            Status::Partial
        } else {
            Status::Complete
        },
        callees: callee_status,
        references: Status::Unknown,
    };
    let n = nodes_v.len() as u64;
    Ok(Outcome {
        result: json!({ "nodes": nodes_v, "edges": edges, "unresolved_indirect": indirect_total, "direction": direction, "depth": depth }),
        coverage: if truncated {
            Coverage::page(0, n, n + 1).with_note("grafo truncado")
        } else {
            Coverage::complete(n)
        },
        locations: locs,
        limitations: lim,
        relationships: rel,
    })
}

/// Rutas de llamada de `from` a `to` (BFS, hasta `max_paths` rutas simples).
pub fn call_paths(
    s: &Session,
    from: &str,
    to: &str,
    max_depth: usize,
    max_paths: usize,
) -> Result<Outcome, String> {
    let a = &s.p().an;
    let src = resolve_function(s, from)?;
    let dst = resolve_function(s, to)?;
    let mut paths: Vec<Vec<(Va, Va)>> = Vec::new(); // (función, sitio de llamada hacia la siguiente)
    let mut q: VecDeque<Vec<(Va, Va)>> = VecDeque::from([vec![(src, 0)]]);
    let mut expanded = 0usize;
    let mut indirect = 0usize;
    while let Some(path) = q.pop_front() {
        if paths.len() >= max_paths || expanded > 200_000 {
            break;
        }
        let Some(&(last, _)) = path.last() else {
            continue;
        };
        if last == dst && path.len() > 1 || (src == dst && path.len() > 1) {
            paths.push(path);
            continue;
        }
        if path.len() > max_depth {
            continue;
        }
        let Some(f) = a.function(last) else { continue };
        expanded += 1;
        indirect += unresolved_indirect(s, f).len();
        for (t, site, _) in callees(s, f) {
            if path.iter().any(|(v, _)| *v == t) {
                continue;
            }
            let mut p = path.clone();
            if let Some(l) = p.last_mut() {
                l.1 = site;
            }
            p.push((t, 0));
            q.push_back(p);
        }
    }
    let mut locs = Vec::new();
    let pv: Vec<Value> = paths
        .iter()
        .map(|p| {
            let steps: Vec<Value> = p
                .iter()
                .map(|(v, site)| {
                    if *site != 0 {
                        locs.push(Location::addr(*site).function(node_name(s, *v)).fact("sitio de llamada en la ruta"));
                    }
                    json!({ "function": format!("{v:#x}"), "name": node_name(s, *v), "call_site": (*site != 0).then(|| format!("{site:#x}")) })
                })
                .collect();
            json!({ "length": p.len() - 1, "steps": steps })
        })
        .collect();
    let mut lim = Vec::new();
    if indirect > 0 {
        lim.push(Limitation::new("unresolved_indirect_calls", format!("{indirect} llamadas indirectas sin resolver en las funciones exploradas: puede haber rutas no vistas")));
    }
    let exhaustive = q.is_empty() && indirect == 0 && paths.len() < max_paths;
    if pv.is_empty() && !exhaustive {
        lim.push(Limitation::new(
            "no_path_not_proof",
            "no se encontró ruta, pero la búsqueda no fue exhaustiva: no prueba que no exista",
        ));
    }
    Ok(Outcome {
        result: json!({ "from": { "address": format!("{src:#x}"), "name": node_name(s, src) }, "to": { "address": format!("{dst:#x}"), "name": node_name(s, dst) }, "paths": pv, "max_depth": max_depth, "exhaustive": exhaustive }),
        coverage: if exhaustive {
            Coverage::complete(pv.len() as u64)
        } else {
            Coverage::unknown(
                "búsqueda limitada por profundidad, nº de rutas o llamadas indirectas",
            )
        },
        locations: locs,
        limitations: lim,
        relationships: RelationshipCoverage {
            callers: Status::Unknown,
            callees: if indirect == 0 {
                Status::Complete
            } else {
                Status::Partial
            },
            references: Status::Unknown,
        },
    })
}

/// Puntos de entrada: entry, exports, métodos ObjC y funciones sin llamantes.
pub fn entry_points(s: &Session) -> BTreeSet<Va> {
    let p = s.p();
    let mut e: BTreeSet<Va> = BTreeSet::new();
    if let Some(en) = p.img.entry {
        e.insert(en);
    }
    for x in &p.img.exports {
        if let Some(a) = x.address {
            e.insert(a);
        }
    }
    for f in &p.an.functions {
        if f.objc_method.is_some() {
            e.insert(f.start);
        }
    }
    e
}

/// Construye rutas desde puntos de entrada hasta `target` (BFS inverso por llamantes).
pub fn build_call_path(
    s: &Session,
    target: &str,
    max_depth: usize,
    max_paths: usize,
) -> Result<Outcome, String> {
    let dst = resolve_function(s, target)?;
    let roots = entry_points(s);
    let mut found: Vec<Vec<(Va, Va)>> = Vec::new();
    let mut q: VecDeque<Vec<(Va, Va)>> = VecDeque::from([vec![(dst, 0)]]);
    let mut steps = 0usize;
    let mut orphan_roots = 0usize;
    while let Some(path) = q.pop_front() {
        if found.len() >= max_paths || steps > 100_000 {
            break;
        }
        steps += 1;
        let Some(&(head, _)) = path.last() else {
            continue;
        };
        let cs = callers(s, head);
        if (roots.contains(&head) && path.len() > 1) || cs.is_empty() {
            if cs.is_empty() && !roots.contains(&head) {
                orphan_roots += 1;
            }
            let mut p = path.clone();
            p.reverse();
            found.push(p);
            continue;
        }
        if path.len() > max_depth {
            continue;
        }
        for (c, site) in cs {
            if path.iter().any(|(v, _)| *v == c) {
                continue;
            }
            let mut p = path.clone();
            p.push((c, site));
            q.push_back(p);
        }
    }
    let mut locs = Vec::new();
    let pv: Vec<Value> = found
        .iter()
        .map(|p| {
            let root = p.first().map(|x| x.0).unwrap_or(dst);
            let steps: Vec<Value> = p
                .iter()
                .map(|(v, site)| {
                    if *site != 0 {
                        locs.push(Location::addr(*site).function(node_name(s, *v)).fact("llamada en la ruta construida"));
                    }
                    json!({ "function": format!("{v:#x}"), "name": node_name(s, *v), "calls_next_at": (*site != 0).then(|| format!("{site:#x}")) })
                })
                .collect();
            let root_kind = if roots.contains(&root) { "entry_point" } else { "no_known_callers" };
            json!({ "root": node_name(s, root), "root_kind": root_kind, "length": p.len() - 1, "steps": steps })
        })
        .collect();
    let mut lim = vec![Limitation::new("static_callers_only", "solo llamadas estáticas: punteros a función, callbacks y mensajes dinámicos pueden añadir rutas")];
    if orphan_roots > 0 {
        lim.push(Limitation::new("unknown_callers", format!("{orphan_roots} rutas terminan en funciones sin llamantes conocidos (posibles callbacks o código muerto)")));
    }
    Ok(Outcome {
        result: json!({ "target": { "address": format!("{dst:#x}"), "name": node_name(s, dst) }, "paths": pv, "entry_points_considered": roots.len() }),
        coverage: Coverage::unknown("la búsqueda inversa se limita a llamadas estáticas"),
        locations: locs,
        limitations: lim,
        relationships: RelationshipCoverage {
            callers: Status::Partial,
            callees: Status::Unknown,
            references: Status::Unknown,
        },
    })
}

/// Feature: semillas (strings, imports, funciones, clases que casan con la
/// consulta) → funciones que las usan → llamantes (depth) y llamadas (1).
pub fn trace_feature(
    s: &Session,
    query: &str,
    depth: usize,
    max_functions: usize,
) -> Result<Outcome, String> {
    let p = s.p();
    let a = &p.an;
    let q = query.to_lowercase();
    let mut seeds: Vec<Value> = Vec::new();
    let mut fset: BTreeMap<Va, (usize, Vec<String>)> = BTreeMap::new(); // función → (distancia, por qué)
    let mut locs = Vec::new();
    let add = |fset: &mut BTreeMap<Va, (usize, Vec<String>)>, f: Va, d: usize, why: String| {
        let e = fset.entry(f).or_insert((d, vec![]));
        e.0 = e.0.min(d);
        if e.1.len() < 6 && !e.1.contains(&why) {
            e.1.push(why);
        }
    };
    for e in s.search.iter().filter(|e| e.key.contains(&q)).take(500) {
        seeds.push(
            json!({ "kind": e.kind, "address": format!("{:#x}", e.address), "label": e.label }),
        );
        match e.kind {
            "string" => {
                if let Some(st) = a.string_at(e.address) {
                    for x in a.string_xrefs(st) {
                        if let Some(f) = a.function_containing(x.from) {
                            add(
                                &mut fset,
                                f.start,
                                0,
                                format!("usa \"{}\"", e.label.chars().take(60).collect::<String>()),
                            );
                            locs.push(Location::addr(x.from).function(f.name.clone()).fact(
                                format!(
                                    "referencia a \"{}\"",
                                    e.label.chars().take(60).collect::<String>()
                                ),
                            ));
                        }
                    }
                }
            }
            "import" | "symbol" => {
                for (c, site) in callers(s, e.address) {
                    add(&mut fset, c, 0, format!("llama a {}", e.label));
                    locs.push(
                        Location::addr(site)
                            .function(node_name(s, c))
                            .fact(format!("llamada a {}", e.label)),
                    );
                }
            }
            "function" | "method" => {
                if let Some(f) = a.function(e.address) {
                    add(&mut fset, f.start, 0, "nombre coincide".into());
                }
            }
            "class" => {
                for f in a.functions.iter().filter(|f| {
                    f.objc_method
                        .as_deref()
                        .is_some_and(|m| m.contains(&format!("[{} ", e.label)))
                }) {
                    add(&mut fset, f.start, 0, format!("método de {}", e.label));
                }
            }
            _ => {}
        }
    }
    // Expandir llamantes
    let mut frontier: Vec<Va> = fset.keys().copied().collect();
    for d in 1..=depth {
        let mut next = Vec::new();
        for f in frontier {
            for (c, _) in callers(s, f) {
                if fset.len() >= max_functions {
                    break;
                }
                if !fset.contains_key(&c) {
                    add(&mut fset, c, d, format!("llama a {}", node_name(s, f)));
                    next.push(c);
                }
            }
        }
        frontier = next;
    }
    let core: Vec<Va> = fset
        .iter()
        .filter(|(_, (d, _))| *d == 0)
        .map(|(v, _)| *v)
        .collect();
    let mut callee_set: BTreeMap<Va, Vec<String>> = BTreeMap::new();
    for f in &core {
        if let Some(func) = a.function(*f) {
            for (t, _, _) in callees(s, func) {
                callee_set.entry(t).or_default().push(node_name(s, *f));
            }
        }
    }
    let funcs: Vec<Value> = fset.iter().map(|(v, (d, why))| json!({ "address": format!("{v:#x}"), "name": node_name(s, *v), "distance": d, "why": why })).collect();
    let callees_v: Vec<Value> = callee_set.iter().take(500).map(|(v, by)| json!({ "address": format!("{v:#x}"), "name": node_name(s, *v), "called_by": by })).collect();
    let mut lim = Vec::new();
    if seeds.is_empty() {
        lim.push(Limitation::new("no_seeds", format!("nada casa con \"{query}\" en funciones, strings, imports o clases (búsqueda por subcadena)")));
    }
    if fset.len() >= max_functions {
        lim.push(Limitation::new(
            "truncated",
            format!("límite de {max_functions} funciones"),
        ));
    }
    lim.push(Limitation::new(
        "lexical_seeds",
        "las semillas se eligen por subcadena: revisa las que no pertenezcan a la feature",
    ));
    Ok(Outcome {
        result: json!({ "query": query, "seeds": seeds, "functions": funcs, "core_callees": callees_v, "depth": depth }),
        coverage: Coverage::unknown("trazado heurístico a partir de semillas léxicas"),
        locations: locs.into_iter().take(500).collect(),
        limitations: lim,
        relationships: RelationshipCoverage {
            callers: Status::Partial,
            callees: Status::Partial,
            references: Status::Complete,
        },
    })
}

/// Acción de UI nativa (iOS/macOS): selector de acción → IMP, quién lo
/// registra (addTarget:action:/IBAction), y qué hace (llamadas y strings).
pub fn trace_ui_action(s: &Session, action: &str, depth: usize) -> Result<Outcome, String> {
    let p = s.p();
    let a = &p.an;
    let q = action.trim().to_string();
    let imps: Vec<&Function> = a
        .functions
        .iter()
        .filter(|f| {
            f.objc_method.as_deref().is_some_and(|m| {
                m.ends_with(&format!(" {q}]")) || m.contains(&format!(" {q}")) && q.contains(':')
            })
        })
        .collect();
    let mut locs = Vec::new();
    let mut lim = Vec::new();
    // Registro: referencias al string del selector (methname) desde código.
    let mut registrations = Vec::new();
    for st in a.strings.iter().filter(|x| x.value == q) {
        for x in a.string_xrefs(st) {
            if let Some(f) = a.function_containing(x.from) {
                registrations
                    .push(json!({ "function": f.name, "address": format!("{:#x}", x.from) }));
                locs.push(
                    Location::addr(x.from)
                        .function(f.name.clone())
                        .fact(format!("referencia al selector {q}")),
                );
            }
        }
    }
    let mut handlers = Vec::new();
    for f in &imps {
        let g = call_graph(s, Some(&format!("{:#x}", f.start)), depth, "callees", 300)?;
        let strings: Vec<String> = a
            .xrefs_from_range(f.start, f.end)
            .iter()
            .filter_map(|x| a.string_at(x.to).map(|st| st.value.clone()))
            .take(50)
            .collect();
        locs.push(
            Location::addr(f.start)
                .function(f.name.clone())
                .fact("IMP de la acción"),
        );
        handlers.push(json!({ "method": f.objc_method, "address": format!("{:#x}", f.start), "strings": strings, "graph": g.result }));
        lim.extend(g.limitations);
    }
    if imps.is_empty() {
        lim.push(Limitation::new("no_handler", format!("no hay métodos ObjC con selector {q} (¿Swift puro con @objc renombrado, SwiftUI o selector dinámico?)")));
    }
    if registrations.is_empty() {
        lim.push(Limitation::new("registration_unknown", "no se encontró el registro en código: puede venir de un storyboard/XIB (conexión de Interface Builder)"));
    }
    Ok(Outcome {
        result: json!({ "action": q, "handlers": handlers, "registrations": registrations }),
        coverage: Coverage::unknown(
            "acciones conectadas en storyboards/XIB no se ven en el binario",
        ),
        locations: locs,
        limitations: lim,
        relationships: RelationshipCoverage {
            callers: Status::Partial,
            callees: Status::Partial,
            references: Status::Complete,
        },
    })
}

/// Índice de funciones por nombre (para comparaciones).
pub fn function_index(s: &Session) -> HashMap<String, Va> {
    s.p()
        .an
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.start))
        .collect()
}
