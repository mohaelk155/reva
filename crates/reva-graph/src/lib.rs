//! Layout de grafos dirigidos por capas (Sugiyama), pensado para CFGs y grafos de
//! llamadas: de arriba abajo, aristas de retroceso (bucles) marcadas, rutas que
//! pasan por nodos ficticios para no atravesar bloques, y puertos repartidos en
//! cada bloque como en IDA.
//!
//! Pasos:
//! 1. Ruptura de ciclos (DFS desde las raíces).
//! 2. Capas por camino más largo, con ancho máximo por capa.
//! 3. Nodos ficticios en aristas largas.
//! 4. Minimización de cruces (baricentro, barridos alternos; se queda el mejor orden).
//! 5. Coordenadas X por medias de vecinos con restricciones de separación.
//! 6. Rutas de aristas.

use serde::Serialize;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy)]
pub struct Node {
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Separación vertical entre capas.
    pub layer_gap: f64,
    /// Separación horizontal mínima entre nodos.
    pub node_gap: f64,
    pub margin: f64,
    /// Iteraciones de minimización de cruces (se reducen en grafos grandes).
    pub iterations: usize,
    /// Ancho mínimo a partir del cual una capa se parte en varias filas.
    pub max_layer_width: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            layer_gap: 48.0,
            node_gap: 28.0,
            margin: 24.0,
            iterations: 24,
            max_layer_width: 2200.0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Placed {
    pub x: f64,
    pub y: f64,
    pub layer: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Route {
    pub points: Vec<(f64, f64)>,
    /// Arista de retroceso (bucle): va hacia arriba.
    pub back: bool,
    pub self_loop: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Layout {
    pub nodes: Vec<Placed>,
    /// Una ruta por arista de entrada, en el mismo orden.
    pub edges: Vec<Route>,
    pub width: f64,
    pub height: f64,
    pub crossings: usize,
}

/// Coloca el grafo. `roots` (p. ej. el bloque de entrada) quedan arriba.
pub fn layout(nodes: &[Node], edges: &[Edge], roots: &[usize], opt: &Options) -> Layout {
    let n = nodes.len();
    if n == 0 {
        return Layout {
            nodes: vec![],
            edges: vec![],
            width: 0.0,
            height: 0.0,
            crossings: 0,
        };
    }
    let valid = |e: &Edge| e.from < n && e.to < n;

    // ---- 1. Ruptura de ciclos -------------------------------------------------
    let mut out: Vec<Vec<usize>> = vec![vec![]; n];
    for (i, e) in edges.iter().enumerate() {
        if valid(e) && e.from != e.to {
            if let Some(o) = out.get_mut(e.from) {
                o.push(i);
            }
        }
    }
    let mut reversed = vec![false; edges.len()];
    {
        // 0 = sin visitar, 1 = en la pila, 2 = terminado
        let mut state = vec![0u8; n];
        let order: Vec<usize> = roots
            .iter()
            .copied()
            .filter(|&r| r < n)
            .chain(0..n)
            .collect();
        for s in order {
            if state.get(s).copied() != Some(0) {
                continue;
            }
            let mut stack: Vec<(usize, usize)> = vec![(s, 0)];
            if let Some(st) = state.get_mut(s) {
                *st = 1;
            }
            while let Some(&mut (v, ref mut k)) = stack.last_mut() {
                let ei = out.get(v).and_then(|o| o.get(*k)).copied();
                match ei {
                    Some(ei) => {
                        *k += 1;
                        let w = edges.get(ei).map(|e| e.to).unwrap_or(v);
                        match state.get(w).copied() {
                            Some(0) => {
                                if let Some(st) = state.get_mut(w) {
                                    *st = 1;
                                }
                                stack.push((w, 0));
                            }
                            Some(1) => {
                                if let Some(r) = reversed.get_mut(ei) {
                                    *r = true;
                                }
                            }
                            _ => {}
                        }
                    }
                    None => {
                        if let Some(st) = state.get_mut(v) {
                            *st = 2;
                        }
                        stack.pop();
                    }
                }
            }
        }
    }
    // Aristas del DAG (orientadas), sin duplicados.
    let mut dag: Vec<(usize, usize)> = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        if !valid(e) || e.from == e.to {
            continue;
        }
        let rev = reversed.get(i).copied().unwrap_or(false);
        dag.push(if rev { (e.to, e.from) } else { (e.from, e.to) });
    }
    dag.sort_unstable();
    dag.dedup();

    // ---- 2. Capas (camino más largo) --------------------------------------------
    let mut succ: Vec<Vec<usize>> = vec![vec![]; n];
    let mut pred: Vec<Vec<usize>> = vec![vec![]; n];
    for &(u, v) in &dag {
        if let Some(s) = succ.get_mut(u) {
            s.push(v);
        }
        if let Some(p) = pred.get_mut(v) {
            p.push(u);
        }
    }
    let mut indeg: Vec<usize> = pred.iter().map(Vec::len).collect();
    let mut q: VecDeque<usize> = (0..n).filter(|&i| indeg.get(i) == Some(&0)).collect();
    let mut topo = Vec::with_capacity(n);
    while let Some(v) = q.pop_front() {
        topo.push(v);
        for &w in succ.get(v).map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(d) = indeg.get_mut(w) {
                *d -= 1;
                if *d == 0 {
                    q.push_back(w);
                }
            }
        }
    }
    // Camino más largo, pero con un ancho máximo por capa: un switch con 160
    // casos no produce una fila de 160 bloques sino varias filas (Coffman-Graham).
    let area: f64 = nodes
        .iter()
        .map(|x| (x.w + opt.node_gap) * (x.h + opt.layer_gap))
        .sum();
    let cap = (area.sqrt() * 1.6).max(opt.max_layer_width);
    let mut layer = vec![0usize; n];
    let mut used: Vec<f64> = Vec::new();
    for &v in &topo {
        let mut l = pred
            .get(v)
            .map(|ps| {
                ps.iter()
                    .filter_map(|&p| layer.get(p))
                    .map(|x| x + 1)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let w = nodes.get(v).map(|x| x.w + opt.node_gap).unwrap_or(0.0);
        loop {
            if used.len() <= l {
                used.resize(l + 1, 0.0);
            }
            let u = used.get(l).copied().unwrap_or(0.0);
            if u == 0.0 || u + w <= cap {
                break;
            }
            l += 1;
        }
        if let Some(u) = used.get_mut(l) {
            *u += w;
        }
        if let Some(x) = layer.get_mut(v) {
            *x = l;
        }
    }
    // Las fuentes que no son raíces bajan hasta justo encima de su primer sucesor.
    let root_set: Vec<bool> = (0..n).map(|i| roots.contains(&i)).collect();
    for &v in topo.iter().rev() {
        if pred.get(v).is_some_and(|p| p.is_empty()) && !root_set.get(v).copied().unwrap_or(false) {
            if let Some(m) = succ
                .get(v)
                .and_then(|s| s.iter().filter_map(|&w| layer.get(w).copied()).min())
            {
                if let Some(l) = layer.get_mut(v) {
                    *l = m.saturating_sub(1);
                }
            }
        }
    }

    // ---- 3. Nodos ficticios ---------------------------------------------------
    // Nodos reales 0..n, ficticios n.. ; cada arista del DAG se convierte en una cadena.
    let mut lay: Vec<usize> = layer.clone();
    let mut width: Vec<f64> = nodes.iter().map(|x| x.w.max(1.0)).collect();
    let mut chains: Vec<Vec<usize>> = Vec::with_capacity(dag.len()); // nodos de la cadena (incl. extremos)
    let mut seg_up: Vec<Vec<usize>> = vec![vec![]; n];
    let mut seg_down: Vec<Vec<usize>> = vec![vec![]; n];
    for &(u, v) in &dag {
        let (lu, lv) = (
            lay.get(u).copied().unwrap_or(0),
            lay.get(v).copied().unwrap_or(0),
        );
        let mut chain = vec![u];
        let mut prev = u;
        for l in lu + 1..lv {
            let d = lay.len();
            lay.push(l);
            width.push(2.0);
            seg_up.push(vec![]);
            seg_down.push(vec![]);
            chain.push(d);
            if let Some(s) = seg_down.get_mut(prev) {
                s.push(d);
            }
            if let Some(s) = seg_up.get_mut(d) {
                s.push(prev);
            }
            prev = d;
        }
        chain.push(v);
        if let Some(s) = seg_down.get_mut(prev) {
            s.push(v);
        }
        if let Some(s) = seg_up.get_mut(v) {
            s.push(prev);
        }
        chains.push(chain);
    }
    let total = lay.len();
    let nlayers = lay.iter().max().map(|m| m + 1).unwrap_or(1);

    // ---- 4. Orden dentro de cada capa ---------------------------------------
    let mut layers: Vec<Vec<usize>> = vec![vec![]; nlayers];
    {
        // Orden inicial por DFS desde las raíces (agrupa ramas).
        let mut seen = vec![false; total];
        let starts: Vec<usize> = roots
            .iter()
            .copied()
            .filter(|&r| r < n)
            .chain(0..total)
            .collect();
        for s in starts {
            if seen.get(s).copied().unwrap_or(true) {
                continue;
            }
            let mut st = vec![s];
            while let Some(v) = st.pop() {
                if seen.get(v).copied().unwrap_or(true) {
                    continue;
                }
                if let Some(x) = seen.get_mut(v) {
                    *x = true;
                }
                if let Some(l) = lay.get(v).and_then(|&l| layers.get_mut(l)) {
                    l.push(v);
                }
                for &w in seg_down
                    .get(v)
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                    .iter()
                    .rev()
                {
                    st.push(w);
                }
            }
        }
    }
    let mut pos = vec![0usize; total];
    let set_pos = |layers: &Vec<Vec<usize>>, pos: &mut Vec<usize>| {
        for l in layers {
            for (i, &v) in l.iter().enumerate() {
                if let Some(p) = pos.get_mut(v) {
                    *p = i;
                }
            }
        }
    };
    set_pos(&layers, &mut pos);
    let count = |layers: &Vec<Vec<usize>>, pos: &Vec<usize>| -> usize {
        let mut c = 0;
        for l in layers.iter().take(nlayers.saturating_sub(1)) {
            let mut pairs: Vec<(usize, usize)> = Vec::new();
            for &v in l {
                for &w in seg_down.get(v).map(Vec::as_slice).unwrap_or(&[]) {
                    pairs.push((
                        pos.get(v).copied().unwrap_or(0),
                        pos.get(w).copied().unwrap_or(0),
                    ));
                }
            }
            c += inversions(&mut pairs);
        }
        c
    };
    let mut best = layers.clone();
    let mut best_c = count(&layers, &pos);
    let iters = if total > 4000 {
        opt.iterations.min(4)
    } else if total > 1500 {
        opt.iterations.min(10)
    } else {
        opt.iterations
    };
    for it in 0..iters {
        if best_c == 0 {
            break;
        }
        let down = it % 2 == 0;
        let range: Vec<usize> = if down {
            (1..nlayers).collect()
        } else {
            (0..nlayers.saturating_sub(1)).rev().collect()
        };
        for li in range {
            let nb = if down { &seg_up } else { &seg_down };
            let Some(l) = layers.get_mut(li) else {
                continue;
            };
            let mut keyed: Vec<(f64, usize, usize)> = l
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let ns = nb.get(v).map(Vec::as_slice).unwrap_or(&[]);
                    let bc = if ns.is_empty() {
                        i as f64
                    } else {
                        ns.iter()
                            .map(|&w| pos.get(w).copied().unwrap_or(0) as f64)
                            .sum::<f64>()
                            / ns.len() as f64
                    };
                    (bc, i, v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            *l = keyed.into_iter().map(|k| k.2).collect();
            for (i, &v) in l.iter().enumerate() {
                if let Some(p) = pos.get_mut(v) {
                    *p = i;
                }
            }
        }
        let c = count(&layers, &pos);
        if c < best_c {
            best_c = c;
            best = layers.clone();
        }
    }
    let layers = best;
    set_pos(&layers, &mut pos);

    // ---- 5. Coordenadas X ------------------------------------------------------
    // Separación según el tipo de vecinos: los ficticios (aristas largas) van juntos.
    let gap_between = |a: usize, b: usize| -> f64 {
        match (a >= n, b >= n) {
            (true, true) => 3.0,
            (false, false) => opt.node_gap,
            _ => opt.node_gap * 0.5,
        }
    };
    let mut cx = vec![0.0f64; total]; // centro
    for l in &layers {
        let mut x = 0.0;
        let mut prev: Option<usize> = None;
        for &v in l {
            let w = width.get(v).copied().unwrap_or(1.0);
            if let Some(p) = prev {
                x += gap_between(p, v);
            }
            if let Some(c) = cx.get_mut(v) {
                *c = x + w / 2.0;
            }
            x += w;
            prev = Some(v);
        }
        let shift = x / 2.0;
        for &v in l {
            if let Some(c) = cx.get_mut(v) {
                *c -= shift;
            }
        }
    }
    let place_layer = |l: &[usize], desired: &[f64], width: &[f64]| -> Vec<f64> {
        let k = l.len();
        let w = |i: usize| l.get(i).and_then(|&v| width.get(v)).copied().unwrap_or(1.0);
        let gap = |i: usize| match (l.get(i), l.get(i + 1)) {
            (Some(&a), Some(&b)) => gap_between(a, b),
            _ => 0.0,
        };
        let d = |i: usize| desired.get(i).copied().unwrap_or(0.0);
        let mut left = vec![0.0; k];
        for i in 0..k {
            let min = if i == 0 {
                f64::NEG_INFINITY
            } else {
                left.get(i - 1).copied().unwrap_or(0.0) + w(i - 1) / 2.0 + gap(i - 1) + w(i) / 2.0
            };
            if let Some(x) = left.get_mut(i) {
                *x = d(i).max(min);
            }
        }
        let mut right = vec![0.0; k];
        for i in (0..k).rev() {
            let max = if i + 1 == k {
                f64::INFINITY
            } else {
                right.get(i + 1).copied().unwrap_or(0.0) - w(i + 1) / 2.0 - gap(i) - w(i) / 2.0
            };
            if let Some(x) = right.get_mut(i) {
                *x = d(i).min(max);
            }
        }
        left.iter()
            .zip(&right)
            .map(|(a, b)| (a + b) / 2.0)
            .collect()
    };
    let passes = if total > 4000 { 4 } else { 10 };
    for it in 0..passes {
        let down = it % 2 == 0;
        let order: Vec<usize> = if down {
            (0..nlayers).collect()
        } else {
            (0..nlayers).rev().collect()
        };
        for li in order {
            let Some(l) = layers.get(li) else { continue };
            let desired: Vec<f64> = l
                .iter()
                .map(|&v| {
                    let mut ns: Vec<usize> = Vec::new();
                    ns.extend(seg_up.get(v).map(Vec::as_slice).unwrap_or(&[]));
                    ns.extend(seg_down.get(v).map(Vec::as_slice).unwrap_or(&[]));
                    // Los ficticios pesan más: mantiene rectas las aristas largas.
                    let own = cx.get(v).copied().unwrap_or(0.0);
                    if ns.is_empty() {
                        return own;
                    }
                    let mut sw = 0.0;
                    let mut sx = 0.0;
                    for &w in &ns {
                        let wt = if w >= n || v >= n { 2.0 } else { 1.0 };
                        sw += wt;
                        sx += wt * cx.get(w).copied().unwrap_or(0.0);
                    }
                    0.25 * own + 0.75 * sx / sw
                })
                .collect();
            let placed = place_layer(l, &desired, &width);
            for (&v, x) in l.iter().zip(placed) {
                if let Some(c) = cx.get_mut(v) {
                    *c = x;
                }
            }
        }
    }

    // Recentrado por capas: cada capa se desplaza en bloque hacia donde la piden
    // sus nodos reales (evita la "escalera" de filas cuando hay muchos ficticios).
    for li in 1..nlayers {
        let Some(l) = layers.get(li) else { continue };
        let reals: Vec<usize> = l.iter().copied().filter(|&v| v < n).collect();
        if reals.is_empty() {
            continue;
        }
        let mut want = 0.0;
        let mut have = 0.0;
        let mut k = 0.0;
        for &v in &reals {
            // Predecesores reales (no los ficticios intermedios, que ya se movieron).
            let ps = pred.get(v).map(Vec::as_slice).unwrap_or(&[]);
            if ps.is_empty() {
                continue;
            }
            want += ps
                .iter()
                .map(|&p| cx.get(p).copied().unwrap_or(0.0))
                .sum::<f64>()
                / ps.len() as f64;
            have += cx.get(v).copied().unwrap_or(0.0);
            k += 1.0;
        }
        if k == 0.0 {
            continue;
        }
        let shift = (want - have) / k;
        if shift.abs() > 1.0 {
            for &v in l {
                if let Some(c) = cx.get_mut(v) {
                    *c += shift;
                }
            }
        }
    }

    // ---- 6. Y y normalización -------------------------------------------------
    let mut layer_h = vec![0.0f64; nlayers];
    for v in 0..n {
        if let (Some(&l), Some(nd)) = (lay.get(v), nodes.get(v)) {
            if let Some(h) = layer_h.get_mut(l) {
                *h = h.max(nd.h);
            }
        }
    }
    let mut layer_y = vec![0.0f64; nlayers];
    let mut y = opt.margin;
    for l in 0..nlayers {
        if let Some(ly) = layer_y.get_mut(l) {
            *ly = y;
        }
        y += layer_h.get(l).copied().unwrap_or(0.0) + opt.layer_gap;
    }
    let height = y - opt.layer_gap + opt.margin;
    let min_x = (0..total)
        .map(|v| cx.get(v).copied().unwrap_or(0.0) - width.get(v).copied().unwrap_or(0.0) / 2.0)
        .fold(f64::INFINITY, f64::min);
    let shift = opt.margin - min_x;
    for c in cx.iter_mut() {
        *c += shift;
    }
    // Hueco para los auto-bucles a la derecha.
    let max_x = (0..total)
        .map(|v| cx.get(v).copied().unwrap_or(0.0) + width.get(v).copied().unwrap_or(0.0) / 2.0)
        .fold(0.0, f64::max);
    let width_total = max_x + opt.margin + 24.0;

    let placed: Vec<Placed> = (0..n)
        .map(|v| {
            let w = nodes.get(v).map(|x| x.w).unwrap_or(0.0);
            let l = lay.get(v).copied().unwrap_or(0);
            Placed {
                x: cx.get(v).copied().unwrap_or(0.0) - w / 2.0,
                y: layer_y.get(l).copied().unwrap_or(0.0),
                layer: l,
            }
        })
        .collect();

    // ---- 7. Rutas ---------------------------------------------------------------
    // Puertos: cada nodo reparte sus salidas (abajo) y entradas (arriba) según la x del otro extremo.
    let chain_of = |u: usize, v: usize| -> Option<&Vec<usize>> {
        dag.binary_search(&(u, v)).ok().and_then(|i| chains.get(i))
    };
    let first_hop = |c: &Vec<usize>| c.get(1).copied().unwrap_or(0);
    let last_hop = |c: &Vec<usize>| c.get(c.len().saturating_sub(2)).copied().unwrap_or(0);
    let mut out_ports: Vec<Vec<(f64, usize)>> = vec![vec![]; n]; // (x del vecino, índice de cadena)
    let mut in_ports: Vec<Vec<(f64, usize)>> = vec![vec![]; n];
    for (ci, c) in chains.iter().enumerate() {
        let (u, v) = (
            c.first().copied().unwrap_or(0),
            c.last().copied().unwrap_or(0),
        );
        if let Some(o) = out_ports.get_mut(u) {
            o.push((cx.get(first_hop(c)).copied().unwrap_or(0.0), ci));
        }
        if let Some(i) = in_ports.get_mut(v) {
            i.push((cx.get(last_hop(c)).copied().unwrap_or(0.0), ci));
        }
    }
    let port_x = |ports: &[(f64, usize)], ci: usize, node: usize| -> f64 {
        let mut ps: Vec<&(f64, usize)> = ports.iter().collect();
        ps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let k = ps.len();
        let i = ps.iter().position(|p| p.1 == ci).unwrap_or(0);
        let w = nodes.get(node).map(|x| x.w).unwrap_or(0.0);
        let step = (w / (k as f64 + 1.0)).min(18.0);
        cx.get(node).copied().unwrap_or(0.0) + (i as f64 - (k as f64 - 1.0) / 2.0) * step
    };
    let bottom = |v: usize| {
        layer_y
            .get(lay.get(v).copied().unwrap_or(0))
            .copied()
            .unwrap_or(0.0)
            + nodes.get(v).map(|x| x.h).unwrap_or(0.0)
    };
    let top = |v: usize| {
        layer_y
            .get(lay.get(v).copied().unwrap_or(0))
            .copied()
            .unwrap_or(0.0)
    };
    let mut routes = Vec::with_capacity(edges.len());
    for (i, e) in edges.iter().enumerate() {
        if !valid(e) {
            routes.push(Route {
                points: vec![],
                back: false,
                self_loop: false,
            });
            continue;
        }
        if e.from == e.to {
            let (p, nd) = (placed.get(e.from), nodes.get(e.from));
            let (x, y, w, h) = (
                p.map(|p| p.x).unwrap_or(0.0),
                p.map(|p| p.y).unwrap_or(0.0),
                nd.map(|n| n.w).unwrap_or(0.0),
                nd.map(|n| n.h).unwrap_or(0.0),
            );
            routes.push(Route {
                points: vec![
                    (x + w, y + h - 10.0),
                    (x + w + 18.0, y + h - 10.0),
                    (x + w + 18.0, y + 10.0),
                    (x + w, y + 10.0),
                ],
                back: true,
                self_loop: true,
            });
            continue;
        }
        let rev = reversed.get(i).copied().unwrap_or(false);
        let (u, v) = if rev { (e.to, e.from) } else { (e.from, e.to) };
        let Some(c) = chain_of(u, v) else {
            routes.push(Route {
                points: vec![],
                back: rev,
                self_loop: false,
            });
            continue;
        };
        let ci = chains.iter().position(|x| std::ptr::eq(x, c)).unwrap_or(0);
        let mut pts = Vec::with_capacity(c.len() * 2);
        pts.push((
            port_x(out_ports.get(u).map(Vec::as_slice).unwrap_or(&[]), ci, u),
            bottom(u),
        ));
        for &d in c.iter().skip(1).take(c.len().saturating_sub(2)) {
            let l = lay.get(d).copied().unwrap_or(0);
            let x = cx.get(d).copied().unwrap_or(0.0);
            let y0 = layer_y.get(l).copied().unwrap_or(0.0);
            pts.push((x, y0));
            pts.push((x, y0 + layer_h.get(l).copied().unwrap_or(0.0)));
        }
        pts.push((
            port_x(in_ports.get(v).map(Vec::as_slice).unwrap_or(&[]), ci, v),
            top(v),
        ));
        if rev {
            pts.reverse();
        }
        routes.push(Route {
            points: pts,
            back: rev,
            self_loop: false,
        });
    }
    Layout {
        nodes: placed,
        edges: routes,
        width: width_total,
        height,
        crossings: best_c,
    }
}

/// Cruces entre pares (pos_arriba, pos_abajo): inversiones, O(m log m).
fn inversions(pairs: &mut [(usize, usize)]) -> usize {
    pairs.sort_unstable();
    let maxv = pairs.iter().map(|p| p.1).max().unwrap_or(0) + 2;
    let mut bit = vec![0usize; maxv + 1];
    let mut total = 0usize;
    for (seen, &(_, b)) in pairs.iter().enumerate() {
        // cuántos ya vistos tienen b' > b
        let mut i = b + 1;
        let mut le = 0;
        while i > 0 {
            le += bit.get(i).copied().unwrap_or(0);
            i -= i & i.wrapping_neg();
        }
        total += seen - le;
        let mut i = b + 1;
        while i <= maxv {
            if let Some(x) = bit.get_mut(i) {
                *x += 1;
            }
            i += i & i.wrapping_neg();
        }
    }
    total
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing)]
    use super::*;

    fn nodes(k: usize) -> Vec<Node> {
        (0..k)
            .map(|i| Node {
                w: 80.0 + (i % 3) as f64 * 30.0,
                h: 40.0 + (i % 2) as f64 * 20.0,
            })
            .collect()
    }

    fn e(list: &[(usize, usize)]) -> Vec<Edge> {
        list.iter().map(|&(from, to)| Edge { from, to }).collect()
    }

    fn no_overlaps(l: &Layout, ns: &[Node]) {
        for i in 0..ns.len() {
            for j in i + 1..ns.len() {
                let (a, b) = (&l.nodes[i], &l.nodes[j]);
                let sep_x = a.x + ns[i].w <= b.x + 0.01 || b.x + ns[j].w <= a.x + 0.01;
                let sep_y = a.y + ns[i].h <= b.y + 0.01 || b.y + ns[j].h <= a.y + 0.01;
                assert!(sep_x || sep_y, "solapan {i} y {j}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn diamond_with_loop() {
        // 0 → 1,2 → 3 → 0 (bucle) y 3 → 4
        let ns = nodes(5);
        let es = e(&[(0, 1), (0, 2), (1, 3), (2, 3), (3, 0), (3, 4)]);
        let l = layout(&ns, &es, &[0], &Options::default());
        assert_eq!(l.nodes[0].layer, 0);
        assert_eq!(l.nodes[1].layer, 1);
        assert_eq!(l.nodes[3].layer, 2);
        assert_eq!(l.nodes[4].layer, 3);
        assert!(l.edges[4].back && !l.edges[0].back);
        assert_eq!(l.crossings, 0);
        no_overlaps(&l, &ns);
        // Las aristas empiezan abajo del origen y acaban arriba del destino.
        let r = &l.edges[0];
        assert!((r.points[0].1 - (l.nodes[0].y + ns[0].h)).abs() < 0.01);
        assert!((r.points.last().unwrap().1 - l.nodes[1].y).abs() < 0.01);
        // La de retroceso va de 3 (abajo) a 0 (arriba).
        let b = &l.edges[4];
        assert!(b.points[0].1 > b.points.last().unwrap().1);
    }

    #[test]
    fn long_edges_get_bends_and_self_loops_are_marked() {
        let ns = nodes(4);
        let es = e(&[(0, 1), (1, 2), (2, 3), (0, 3), (2, 2)]);
        let l = layout(&ns, &es, &[0], &Options::default());
        assert!(
            l.edges[3].points.len() >= 4,
            "la arista larga pasa por ficticios"
        );
        assert!(l.edges[4].self_loop);
        no_overlaps(&l, &ns);
    }

    #[test]
    fn crossing_minimization_untangles() {
        // K2,2 cruzado artificialmente + cadena: debe quedar sin cruces.
        let ns = nodes(6);
        let es = e(&[(0, 2), (0, 3), (1, 4), (1, 5), (2, 5), (3, 4)]);
        let l = layout(&ns, &es, &[0, 1], &Options::default());
        assert!(l.crossings <= 1, "{}", l.crossings);
    }

    #[test]
    fn large_random_graph_is_fast_and_valid() {
        let k = 3000;
        let ns = nodes(k);
        let mut es = Vec::new();
        let mut s: u64 = 12345;
        for i in 1..k {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let from = (s >> 33) as usize % i;
            es.push(Edge { from, to: i });
            if i % 3 == 0 {
                es.push(Edge {
                    from: i,
                    to: (s >> 20) as usize % i,
                });
            }
        }
        let t = std::time::Instant::now();
        let l = layout(&ns, &es, &[0], &Options::default());
        assert!(t.elapsed().as_secs_f64() < 3.0, "{:?}", t.elapsed());
        assert_eq!(l.nodes.len(), k);
        assert!(l.edges.iter().all(|r| r.points.len() >= 2));
        // Sin solapes dentro de cada capa.
        let mut by_layer: std::collections::HashMap<usize, Vec<(f64, f64)>> = Default::default();
        for (i, p) in l.nodes.iter().enumerate() {
            by_layer
                .entry(p.layer)
                .or_default()
                .push((p.x, p.x + ns[i].w));
        }
        for v in by_layer.values_mut() {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            for w in v.windows(2) {
                assert!(w[0].1 <= w[1].0 + 0.01);
            }
        }
    }

    #[test]
    fn huge_switch_wraps_into_rows() {
        // 1 despachador → 200 casos → 1 salida: no debe quedar una fila de 200.
        let k = 202;
        let ns: Vec<Node> = (0..k).map(|_| Node { w: 120.0, h: 60.0 }).collect();
        let mut es: Vec<Edge> = (1..k - 1).map(|i| Edge { from: 0, to: i }).collect();
        es.extend((1..k - 1).map(|i| Edge { from: i, to: k - 1 }));
        let l = layout(&ns, &es, &[0], &Options::default());
        let mut ext: std::collections::BTreeMap<usize, (f64, f64, usize)> = Default::default();
        for p in &l.nodes {
            let e = ext.entry(p.layer).or_insert((f64::MAX, 0.0, 0));
            e.0 = e.0.min(p.x);
            e.1 = e.1.max(p.x + 120.0);
            e.2 += 1;
        }
        assert!(
            l.width < l.height * 5.0,
            "{} x {} {:?}",
            l.width,
            l.height,
            ext
        );
        let rows: Vec<&(f64, f64, usize)> = ext.values().filter(|e| e.2 == 19).collect();
        assert!(
            rows.windows(2).all(|w| (w[0].0 - w[1].0).abs() < 1.0),
            "filas alineadas: {ext:?}"
        );
        assert!(l.nodes[k - 1].layer > l.nodes.iter().take(k - 1).map(|p| p.layer).max().unwrap());
        assert!(l.edges.iter().all(|r| r.points.len() >= 2));
    }

    #[test]
    fn inversions_counts_crossings() {
        assert_eq!(inversions(&mut [(0, 1), (1, 0)]), 1);
        assert_eq!(inversions(&mut [(0, 0), (1, 1), (2, 2)]), 0);
        assert_eq!(inversions(&mut [(0, 2), (1, 1), (2, 0)]), 3);
        assert_eq!(layout(&[], &[], &[], &Options::default()).nodes.len(), 0);
    }
}
