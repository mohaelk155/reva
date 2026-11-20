// Índices de bloque acotados por el propio grafo (vectores de tamaño `n`/`n+1`).
#![allow(clippy::indexing_slicing)]
//! Estructuración del CFG en C: if/else, while, do/while, switch, break/continue, goto.

use crate::expr::{render, E};
use crate::{BlockOut, Ctx, DLine, Graph, TermE};
use reva_core::Va;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq)]
pub enum LoopK {
    Inf,
    While(E),
    DoWhile(E),
}

/// Sentencia del pseudo-C.
#[derive(Debug, Clone, PartialEq)]
pub enum S {
    Nop,
    Assign(E, E, Option<Va>),
    Expr(E, Option<Va>),
    Asm(String, Option<Va>),
    Return(Option<E>),
    If(E, Vec<S>, Vec<S>),
    Loop(LoopK, Vec<S>),
    Switch(E, Vec<(Vec<u64>, Vec<S>)>),
    Break,
    Continue,
    Goto(Va),
    Label(Va),
}

struct Loop {
    body: HashSet<usize>,
    follow: Option<usize>,
}

struct St<'g> {
    g: &'g Graph,
    outs: Vec<Option<BlockOut>>,
    small: HashMap<usize, (Vec<S>, Option<S>)>,
    /// Bloques pequeños que acaban en salto: se duplican en vez de `goto`.
    jcopies: HashMap<usize, (Vec<S>, usize)>,
    ipdom: Vec<Option<usize>>,
    loops: HashMap<usize, Loop>,
    emitted: Vec<bool>,
    ctx: Vec<usize>,
    gotos: HashSet<Va>,
}

pub(crate) fn rpo(n: usize, entry: usize, succ: &dyn Fn(usize) -> Vec<usize>) -> Vec<usize> {
    let mut seen = vec![false; n];
    let mut post = Vec::new();
    let mut stack: Vec<(usize, usize)> = vec![(entry, 0)];
    if let Some(s) = seen.get_mut(entry) {
        *s = true;
    }
    while let Some((v, i)) = stack.pop() {
        let ss = succ(v);
        if let Some(&w) = ss.get(i) {
            stack.push((v, i + 1));
            if seen.get(w) == Some(&false) {
                seen[w] = true;
                stack.push((w, 0));
            }
        } else {
            post.push(v);
        }
    }
    post.reverse();
    post
}

/// Dominadores inmediatos (Cooper–Harvey–Kennedy).
fn idoms(
    n: usize,
    entry: usize,
    succ: &dyn Fn(usize) -> Vec<usize>,
    pred: &dyn Fn(usize) -> Vec<usize>,
) -> Vec<Option<usize>> {
    let order = rpo(n, entry, succ);
    let mut pos = vec![usize::MAX; n];
    for (i, &v) in order.iter().enumerate() {
        pos[v] = i;
    }
    let mut idom: Vec<Option<usize>> = vec![None; n];
    idom[entry] = Some(entry);
    let mut changed = true;
    let mut guard = 0;
    while changed && guard < 100 {
        changed = false;
        guard += 1;
        for &v in order.iter().skip(1) {
            let mut new: Option<usize> = None;
            for p in pred(v) {
                if idom.get(p).copied().flatten().is_none() {
                    continue;
                }
                new = Some(match new {
                    None => p,
                    Some(mut a) => {
                        let mut b = p;
                        let mut g2 = 0;
                        while a != b && g2 < 10_000 {
                            g2 += 1;
                            while pos[a] > pos[b] {
                                a = idom[a].unwrap_or(entry);
                            }
                            while pos[b] > pos[a] {
                                b = idom[b].unwrap_or(entry);
                            }
                        }
                        a
                    }
                });
            }
            if new.is_some() && idom[v] != new {
                idom[v] = new;
                changed = true;
            }
        }
    }
    idom
}

fn dominates(idom: &[Option<usize>], a: usize, mut b: usize) -> bool {
    for _ in 0..10_000 {
        if a == b {
            return true;
        }
        match idom.get(b).copied().flatten() {
            Some(p) if p != b => b = p,
            _ => return false,
        }
    }
    false
}

pub(crate) fn structure(g: &Graph, outs: Vec<BlockOut>) -> Vec<S> {
    let n = g.blocks.len();
    let succ = |i: usize| g.succs(i);
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        for s in g.succs(i) {
            if let Some(p) = preds.get_mut(s) {
                p.push(i);
            }
        }
    }
    let pred = |i: usize| preds.get(i).cloned().unwrap_or_default();
    let dom = idoms(n, 0, &succ, &pred);
    // Post-dominadores: grafo inverso con salida virtual `n`.
    let exits: Vec<usize> = (0..n).filter(|&i| g.succs(i).is_empty()).collect();
    let rsucc = |i: usize| if i == n { exits.clone() } else { pred(i) };
    let rpred = |i: usize| {
        if i == n {
            vec![]
        } else {
            let mut v = g.succs(i);
            if v.is_empty() {
                v.push(n);
            }
            v
        }
    };
    let pdom = idoms(n + 1, n, &rsucc, &rpred);
    let ipdom: Vec<Option<usize>> = (0..n)
        .map(|i| pdom.get(i).copied().flatten().filter(|&p| p != n && p != i))
        .collect();

    // Bucles naturales.
    let mut loops: HashMap<usize, Loop> = HashMap::new();
    for u in 0..n {
        for h in g.succs(u) {
            if dom.get(u).copied().flatten().is_some() && dominates(&dom, h, u) {
                let l = loops.entry(h).or_insert_with(|| Loop {
                    body: HashSet::from([h]),
                    follow: None,
                });
                let mut work = vec![u];
                while let Some(x) = work.pop() {
                    if l.body.insert(x) {
                        work.extend(pred(x));
                    }
                }
            }
        }
    }
    let order = rpo(n, 0, &succ);
    let mut pos = vec![usize::MAX; n];
    for (i, &v) in order.iter().enumerate() {
        pos[v] = i;
    }
    for l in loops.values_mut() {
        let mut exits: Vec<usize> = l
            .body
            .iter()
            .flat_map(|&b| g.succs(b))
            .filter(|s| !l.body.contains(s))
            .collect();
        exits.sort_by_key(|&e| pos.get(e).copied().unwrap_or(usize::MAX));
        exits.dedup();
        l.follow = exits.first().copied();
    }

    // Bloques terminales pequeños: se duplican en vez de usar goto.
    let mut small = HashMap::new();
    for (i, o) in outs.iter().enumerate() {
        if o.stmts.len() <= 2 {
            let t = match &o.term {
                TermE::Ret(e) => Some(S::Return(e.clone())),
                TermE::Tail(e, void) => {
                    if *void {
                        None
                    } else {
                        Some(S::Return(Some(e.clone())))
                    }
                }
                _ => continue,
            };
            let mut stmts = o.stmts.clone();
            if let (TermE::Tail(e, true), None) = (&o.term, &t) {
                stmts.push(S::Expr(e.clone(), None));
                stmts.push(S::Return(None));
            }
            small.insert(i, (stmts, t));
        }
    }

    let mut jcopies = HashMap::new();
    for (i, o) in outs.iter().enumerate() {
        if let TermE::Jump(t) = o.term {
            if o.stmts.len() <= 3 && !loops.contains_key(&i) {
                jcopies.insert(i, (o.stmts.clone(), t));
            }
        }
    }
    let mut st = St {
        g,
        outs: outs.into_iter().map(Some).collect(),
        small,
        jcopies,
        ipdom,
        loops,
        emitted: vec![false; n],
        ctx: Vec::new(),
        gotos: HashSet::new(),
    };
    let mut body = Vec::new();
    st.seq(0, None, &mut body);
    // Bloques referenciados por goto que no se emitieron.
    for _ in 0..n {
        let missing: Vec<usize> = (0..n)
            .filter(|&i| !st.emitted[i] && st.gotos.contains(&g.blocks[i].start))
            .collect();
        if missing.is_empty() {
            break;
        }
        for i in missing {
            st.ctx.clear();
            st.seq(i, None, &mut body);
        }
    }
    let gotos = st.gotos.clone();
    let mut body = cleanup(body);
    // Etiquetas sin goto fuera.
    strip_labels(&mut body, &gotos);
    if matches!(body.last(), Some(S::Return(None))) {
        body.pop();
    }
    body
}

impl St<'_> {
    fn start(&self, i: usize) -> Va {
        self.g.blocks.get(i).map_or(0, |b| b.start)
    }

    fn edge(&mut self, to: usize) -> Option<S> {
        let depth = self.ctx.len();
        for (k, &h) in self.ctx.iter().enumerate().rev() {
            let inner = k + 1 == depth;
            let follow = self.loops.get(&h).and_then(|l| l.follow);
            if to == h {
                if inner {
                    return Some(S::Continue);
                }
                self.gotos.insert(self.start(to));
                return Some(S::Goto(self.start(to)));
            }
            if Some(to) == follow {
                if inner {
                    return Some(S::Break);
                }
                self.gotos.insert(self.start(to));
                return Some(S::Goto(self.start(to)));
            }
        }
        if let Some(&h) = self.ctx.last() {
            let inside = self.loops.get(&h).is_some_and(|l| l.body.contains(&to));
            if !inside {
                if let Some((stmts, t)) = self.small.get(&to).cloned() {
                    let mut v = stmts;
                    v.extend(t);
                    return Some(S::If(E::Const(1), v, vec![]));
                }
                self.gotos.insert(self.start(to));
                return Some(S::Goto(self.start(to)));
            }
        }
        None
    }

    fn join(&self, b: usize) -> Option<usize> {
        let j = self.ipdom.get(b).copied().flatten()?;
        if let Some(&h) = self.ctx.last() {
            let l = self.loops.get(&h)?;
            if !l.body.contains(&j) || j == h {
                return None;
            }
        }
        if self.emitted.get(j) == Some(&true) {
            return None;
        }
        Some(j)
    }

    fn branch(&mut self, x: usize, j: Option<usize>) -> Vec<S> {
        if Some(x) == j {
            return vec![];
        }
        if let Some(s) = self.edge(x) {
            return vec![s];
        }
        let mut v = Vec::new();
        self.seq(x, j, &mut v);
        v
    }

    fn seq(&mut self, mut cur: usize, stop: Option<usize>, out: &mut Vec<S>) {
        let mut first = true;
        for _ in 0..100_000 {
            if Some(cur) == stop {
                return;
            }
            if !first {
                if let Some(s) = self.edge(cur) {
                    out.push(s);
                    return;
                }
            }
            first = false;
            if self.emitted.get(cur) != Some(&false) {
                if let Some((stmts, t)) = self.small.get(&cur).cloned() {
                    out.extend(stmts);
                    out.extend(t);
                    return;
                }
                if let Some((stmts, t)) = self.jcopies.get(&cur).cloned() {
                    if !self.ctx.contains(&cur) {
                        out.extend(stmts);
                        cur = t;
                        continue;
                    }
                }
                self.gotos.insert(self.start(cur));
                out.push(S::Goto(self.start(cur)));
                return;
            }
            if self.loops.contains_key(&cur) && !self.ctx.contains(&cur) {
                self.ctx.push(cur);
                let mut body = Vec::new();
                self.seq(cur, None, &mut body);
                self.ctx.pop();
                out.push(S::Loop(LoopK::Inf, body));
                match self.loops.get(&cur).and_then(|l| l.follow) {
                    Some(f) => {
                        cur = f;
                        continue;
                    }
                    None => return,
                }
            }
            match self.emit_block(cur, out) {
                Some(n) => cur = n,
                None => return,
            }
        }
    }

    fn emit_block(&mut self, b: usize, out: &mut Vec<S>) -> Option<usize> {
        self.emitted[b] = true;
        out.push(S::Label(self.start(b)));
        let o = self.outs.get_mut(b)?.take()?;
        out.extend(o.stmts);
        match o.term {
            TermE::Ret(e) => {
                out.push(S::Return(e));
                None
            }
            TermE::Tail(e, void) => {
                if void {
                    out.push(S::Expr(e, None));
                    out.push(S::Return(None));
                } else {
                    out.push(S::Return(Some(e)));
                }
                None
            }
            TermE::Stop => None,
            TermE::Jump(t) => Some(t),
            TermE::Cond(c, t, f) => {
                let j = self.join(b);
                let then = self.branch(t, j);
                let els = self.branch(f, j);
                out.push(make_if(c, then, els));
                let j = j?;
                if let Some(s) = self.edge(j) {
                    out.push(s);
                    return None;
                }
                Some(j)
            }
            TermE::Switch(e, cases) => {
                let j = self.join(b);
                let mut groups: Vec<(Vec<u64>, usize)> = Vec::new();
                for (k, t) in cases {
                    match groups.iter_mut().find(|g| g.1 == t) {
                        Some(g) => g.0.push(k),
                        None => groups.push((vec![k], t)),
                    }
                }
                let mut arms = Vec::new();
                for (ks, t) in groups {
                    let mut body = self.branch(t, j);
                    if !ends_flow(&body) {
                        body.push(S::Break);
                    }
                    arms.push((ks, body));
                }
                out.push(S::Switch(e, arms));
                j
            }
        }
    }
}

fn ends_flow(v: &[S]) -> bool {
    match v.iter().rev().find(|s| !matches!(s, S::Label(_) | S::Nop)) {
        Some(S::Return(_) | S::Break | S::Continue | S::Goto(_)) => true,
        Some(S::If(_, a, b)) => !b.is_empty() && ends_flow(a) && ends_flow(b),
        _ => false,
    }
}

fn make_if(c: E, then: Vec<S>, els: Vec<S>) -> S {
    let empty = |v: &Vec<S>| v.iter().all(|s| matches!(s, S::Label(_) | S::Nop));
    if empty(&then) && !empty(&els) {
        return S::If(c.lnot(), els, then);
    }
    S::If(c, then, els)
}

/// Simplificaciones: bucles while/do-while, continue final, ifs vacíos…
fn cleanup(v: Vec<S>) -> Vec<S> {
    let mut out: Vec<S> = Vec::new();
    for s in v {
        match s {
            S::Nop => {}
            S::If(E::Const(1), a, _) => out.extend(cleanup(a)),
            S::If(c, a, b) => {
                let a = cleanup(a);
                let b = cleanup(b);
                let ea = a.iter().all(|s| matches!(s, S::Label(_)));
                let eb = b.iter().all(|s| matches!(s, S::Label(_)));
                if ea && eb {
                    out.extend(a);
                    out.extend(b);
                    continue;
                }
                // if (c) continue; else break;  →  if (!c) break; continue;
                if matches!(a.as_slice(), [S::Continue]) && matches!(b.as_slice(), [S::Break]) {
                    out.push(S::If(c.lnot(), vec![S::Break], vec![]));
                    out.push(S::Continue);
                    continue;
                }
                // if (c) { X; break/return } else { Y }  →  if (c) { X; break } Y
                if !eb && ends_flow(&a) {
                    out.push(make_if(c, a, vec![]));
                    out.extend(b);
                    continue;
                }
                out.push(make_if(c, a, b));
            }
            S::Loop(k, body) => {
                let mut body = cleanup(body);
                strip_trailing_continue(&mut body);
                out.push(loop_form(k, body));
            }
            S::Switch(e, arms) => out.push(S::Switch(
                e,
                arms.into_iter().map(|(k, b)| (k, cleanup(b))).collect(),
            )),
            S::Return(Some(E::Var(v))) => {
                // x = f(...); return x;  →  return f(...);
                if let Some(S::Assign(E::Var(l), e, _)) = out.last() {
                    if *l == v {
                        let e = e.clone();
                        out.pop();
                        out.push(S::Return(Some(e)));
                        continue;
                    }
                }
                out.push(S::Return(Some(E::Var(v))));
            }
            x => out.push(x),
        }
    }
    out
}

fn strip_trailing_continue(body: &mut Vec<S>) {
    loop {
        match body.last_mut() {
            Some(S::Continue) => {
                body.pop();
            }
            Some(S::If(_, a, b)) => {
                strip_trailing_continue(a);
                strip_trailing_continue(b);
                break;
            }
            Some(S::Label(_)) => {
                // Las etiquetas al final no cuentan; mira lo anterior.
                let l = body.pop();
                strip_trailing_continue(body);
                if let Some(l) = l {
                    body.push(l);
                }
                break;
            }
            _ => break,
        }
    }
}

fn has_continue(v: &[S]) -> bool {
    v.iter().any(|s| match s {
        S::Continue => true,
        S::If(_, a, b) => has_continue(a) || has_continue(b),
        S::Switch(_, arms) => arms.iter().any(|(_, b)| has_continue(b)),
        _ => false,
    })
}

fn loop_form(k: LoopK, mut body: Vec<S>) -> S {
    if k != LoopK::Inf {
        return S::Loop(k, body);
    }
    // while (1) { if (c) break; … } → while (!c) { … }
    let first = body.iter().position(|s| !matches!(s, S::Label(_)));
    if let Some(i) = first {
        if let Some(S::If(c, a, b)) = body.get(i) {
            if b.is_empty()
                && matches!(a.as_slice(), [S::Break])
                && body[..i].iter().all(|s| matches!(s, S::Label(_)))
            {
                let c = c.clone().lnot();
                body.remove(i);
                return S::Loop(LoopK::While(c), body);
            }
        }
    }
    // while (1) { …; if (c) break; } → do { … } while (!c);
    if let Some(S::If(c, a, b)) = body.last() {
        if b.is_empty() && matches!(a.as_slice(), [S::Break]) {
            let c = c.clone().lnot();
            body.pop();
            if !has_continue(&body) {
                return S::Loop(LoopK::DoWhile(c), body);
            }
            body.push(S::If(c.lnot(), vec![S::Break], vec![]));
        }
    }
    S::Loop(LoopK::Inf, body)
}

fn strip_labels(v: &mut Vec<S>, gotos: &HashSet<Va>) {
    v.retain(|s| !matches!(s, S::Label(a) if !gotos.contains(a)));
    for s in v.iter_mut() {
        match s {
            S::If(_, a, b) => {
                strip_labels(a, gotos);
                strip_labels(b, gotos);
            }
            S::Loop(_, b) => strip_labels(b, gotos),
            S::Switch(_, arms) => {
                for (_, b) in arms {
                    strip_labels(b, gotos);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn collect(v: &[S], f: &mut dyn FnMut(&E)) {
    for s in v {
        match s {
            S::Assign(a, b, _) => {
                f(a);
                f(b);
            }
            S::Expr(e, _) | S::Return(Some(e)) => f(e),
            S::If(c, a, b) => {
                f(c);
                collect(a, f);
                collect(b, f);
            }
            S::Loop(k, b) => {
                if let LoopK::While(c) | LoopK::DoWhile(c) = k {
                    f(c);
                }
                collect(b, f);
            }
            S::Switch(e, arms) => {
                f(e);
                for (_, b) in arms {
                    collect(b, f);
                }
            }
            _ => {}
        }
    }
}

fn cond_text(c: &E, cx: &Ctx) -> String {
    render(c, cx)
}

pub(crate) fn print(v: &[S], ind: usize, cx: &Ctx, out: &mut Vec<DLine>) {
    let pad = "  ".repeat(ind);
    for s in v {
        match s {
            S::Nop => {}
            S::Label(a) => out.push(DLine {
                text: format!("{}loc_{a:X}:", "  ".repeat(ind.saturating_sub(1))),
                addr: Some(*a),
            }),
            S::Assign(l, r, pc) => {
                let lt = render(l, cx);
                let rt = render(r, cx);
                // x = x op y → x op= y
                let text = match r {
                    E::Bin(op, a, b)
                        if **a == *l
                            && !matches!(
                                op,
                                crate::expr::Bin::LAnd
                                    | crate::expr::Bin::LOr
                                    | crate::expr::Bin::Ror
                                    | crate::expr::Bin::Asr
                                    | crate::expr::Bin::UDiv
                            ) =>
                    {
                        let sym = match op {
                            crate::expr::Bin::Add => "+",
                            crate::expr::Bin::Sub => "-",
                            crate::expr::Bin::Mul => "*",
                            crate::expr::Bin::SDiv => "/",
                            crate::expr::Bin::And => "&",
                            crate::expr::Bin::Or => "|",
                            crate::expr::Bin::Xor => "^",
                            crate::expr::Bin::Shl => "<<",
                            _ => ">>",
                        };
                        let bt = render(b, cx);
                        if (*op == crate::expr::Bin::Add || *op == crate::expr::Bin::Sub)
                            && bt == "1"
                        {
                            format!("{pad}{lt}{}{};", sym, sym)
                        } else {
                            format!("{pad}{lt} {sym}= {bt};")
                        }
                    }
                    _ => format!("{pad}{lt} = {rt};"),
                };
                out.push(DLine { text, addr: *pc });
            }
            S::Expr(e, pc) => out.push(DLine {
                text: format!("{pad}{};", render(e, cx)),
                addr: *pc,
            }),
            S::Asm(t, pc) => out.push(DLine {
                text: format!("{pad}__asm__(\"{t}\");"),
                addr: *pc,
            }),
            S::Return(e) => out.push(DLine {
                text: match e {
                    Some(e) => format!("{pad}return {};", render(e, cx)),
                    None => format!("{pad}return;"),
                },
                addr: None,
            }),
            S::Break => out.push(DLine {
                text: format!("{pad}break;"),
                addr: None,
            }),
            S::Continue => out.push(DLine {
                text: format!("{pad}continue;"),
                addr: None,
            }),
            S::Goto(a) => out.push(DLine {
                text: format!("{pad}goto loc_{a:X};"),
                addr: Some(*a),
            }),
            S::If(c, a, b) => {
                let mut c = c.clone();
                let mut a: &Vec<S> = a;
                let mut b: &Vec<S> = b;
                let mut first = true;
                loop {
                    let kw = if first { "if" } else { "else if" };
                    let lead = if first {
                        pad.clone()
                    } else {
                        format!("{pad}}} ")
                    };
                    out.push(DLine {
                        text: format!("{lead}{kw} ( {} )", cond_text(&c, cx))
                            .replace("( ", "(")
                            .replace(" )", ")")
                            + " {",
                        addr: None,
                    });
                    print(a, ind + 1, cx, out);
                    first = false;
                    match b.as_slice() {
                        [] => {
                            out.push(DLine {
                                text: format!("{pad}}}"),
                                addr: None,
                            });
                            break;
                        }
                        [S::If(c2, a2, b2)] => {
                            c = c2.clone();
                            a = a2;
                            b = b2;
                        }
                        _ => {
                            out.push(DLine {
                                text: format!("{pad}}} else {{"),
                                addr: None,
                            });
                            print(b, ind + 1, cx, out);
                            out.push(DLine {
                                text: format!("{pad}}}"),
                                addr: None,
                            });
                            break;
                        }
                    }
                }
            }
            S::Loop(k, body) => match k {
                LoopK::Inf => {
                    out.push(DLine {
                        text: format!("{pad}while (1) {{"),
                        addr: None,
                    });
                    print(body, ind + 1, cx, out);
                    out.push(DLine {
                        text: format!("{pad}}}"),
                        addr: None,
                    });
                }
                LoopK::While(c) => {
                    out.push(DLine {
                        text: format!("{pad}while ({}) {{", cond_text(c, cx)),
                        addr: None,
                    });
                    print(body, ind + 1, cx, out);
                    out.push(DLine {
                        text: format!("{pad}}}"),
                        addr: None,
                    });
                }
                LoopK::DoWhile(c) => {
                    out.push(DLine {
                        text: format!("{pad}do {{"),
                        addr: None,
                    });
                    print(body, ind + 1, cx, out);
                    out.push(DLine {
                        text: format!("{pad}}} while ({});", cond_text(c, cx)),
                        addr: None,
                    });
                }
            },
            S::Switch(e, arms) => {
                out.push(DLine {
                    text: format!("{pad}switch ({}) {{", render(e, cx)),
                    addr: None,
                });
                for (ks, body) in arms {
                    let labels: Vec<String> = ks.iter().map(|k| format!("case {k}:")).collect();
                    for chunk in labels.chunks(8) {
                        out.push(DLine {
                            text: format!("{pad}  {}", chunk.join(" ")),
                            addr: None,
                        });
                    }
                    print(body, ind + 2, cx, out);
                }
                out.push(DLine {
                    text: format!("{pad}}}"),
                    addr: None,
                });
            }
        }
    }
}
