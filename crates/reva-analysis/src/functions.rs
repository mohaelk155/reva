//! Detección de funciones, CFG, jump tables, thunks y `noreturn`.

use crate::code::{is_padding, CodeMap};
use crate::model::{Block, BlockEnd, FuncSource, Function, JumpTable};
use reva_arch::arm64::{decode, looks_like_prologue, Flow, Op};
use reva_core::{Diagnostics, Va};
use reva_macho::MachO;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Imports que nunca retornan.
pub const NORETURN_IMPORTS: &[&str] = &[
    "_abort",
    "_exit",
    "__exit",
    "___stack_chk_fail",
    "___assert_rtn",
    "_objc_terminate",
    "___cxa_throw",
    "___cxa_rethrow",
    "__Unwind_Resume",
    "_pthread_exit",
    "_longjmp",
    "_siglongjmp",
    "___cxa_bad_cast",
    "___cxa_bad_typeid",
    "__ZSt9terminatev",
    "_objc_exception_throw",
    "_dispatch_main",
    "_xpc_main",
    "___builtin_trap",
    "_swift_unexpectedError",
];

/// Límite de instrucciones por función (defensa ante código basura).
const MAX_FUNC_INSNS: usize = 200_000;

/// Contexto compartido para explorar funciones.
pub struct Explorer<'c, 'a> {
    pub img: &'c MachO<'a>,
    pub code: &'c CodeMap<'a>,
    /// Direcciones de stubs (destinos externos).
    pub stubs: &'c HashSet<Va>,
    /// Inicios de función conocidos.
    pub starts: HashSet<Va>,
    /// Destinos que no retornan (stubs o funciones).
    pub noreturn: HashSet<Va>,
}

/// Resultado crudo de explorar una función.
pub struct Explored {
    pub blocks: Vec<Block>,
    pub insn_count: usize,
    pub calls: Vec<Va>,
    pub tail_calls: Vec<Va>,
    pub jump_tables: Vec<JumpTable>,
}

impl Explorer<'_, '_> {
    fn is_external_target(&self, start: Va, t: Va) -> bool {
        self.stubs.contains(&t)
            || (t != start && self.starts.contains(&t))
            || !self.code.contains(t)
    }

    /// Recorrido recursivo del CFG desde `start`.
    pub fn explore(&self, start: Va) -> Explored {
        let mut blocks: BTreeMap<Va, Block> = BTreeMap::new();
        let mut queue = vec![start];
        let mut calls = Vec::new();
        let mut tail_calls = Vec::new();
        let mut jump_tables = Vec::new();
        let mut insns = 0usize;

        while let Some(b) = queue.pop() {
            if blocks.contains_key(&b) || !self.code.contains(b) {
                continue;
            }
            // ¿Cae en medio de un bloque existente? → partirlo.
            if let Some((&s, blk)) = blocks.range(..b).next_back() {
                if b < blk.end {
                    let mut tail = blk.clone();
                    tail.start = b;
                    if let Some(head) = blocks.get_mut(&s) {
                        head.end = b;
                        head.succs = vec![b];
                        head.kind = BlockEnd::Fallthrough;
                    }
                    blocks.insert(b, tail);
                    continue;
                }
            }
            let next_block = blocks.range(b + 1..).next().map(|(&k, _)| k);
            let mut pc = b;
            let (kind, succs) = loop {
                if pc != b && next_block == Some(pc) {
                    break (BlockEnd::Fallthrough, vec![pc]);
                }
                let Some(w) = self.code.word(pc) else {
                    break (BlockEnd::Invalid, vec![]);
                };
                insns += 1;
                if insns > MAX_FUNC_INSNS {
                    break (BlockEnd::Invalid, vec![]);
                }
                let s = decode(pc, w);
                let next = pc + 4;
                match s.flow {
                    Flow::Seq | Flow::IndirectCall(_) => {
                        if is_invalid_insn(w) {
                            break (BlockEnd::Trap, vec![]);
                        }
                    }
                    Flow::Call(t) => {
                        calls.push(t);
                        if self.noreturn.contains(&t) {
                            pc = next;
                            break (BlockEnd::NoReturnCall, vec![]);
                        }
                    }
                    Flow::CondJump(t) => {
                        pc = next;
                        break (BlockEnd::CondJump, vec![t, next]);
                    }
                    Flow::Jump(t) => {
                        pc = next;
                        if self.is_external_target(start, t) {
                            tail_calls.push(t);
                            break (BlockEnd::TailCall, vec![]);
                        }
                        break (BlockEnd::Jump, vec![t]);
                    }
                    Flow::Return => {
                        pc = next;
                        break (BlockEnd::Return, vec![]);
                    }
                    Flow::IndirectJump(r) => {
                        let at = pc;
                        pc = next;
                        if let Some(jt) = self.jump_table(at, r) {
                            let succs = jt.targets.clone();
                            jump_tables.push(jt);
                            break (BlockEnd::JumpTable, succs);
                        }
                        break (BlockEnd::IndirectJump, vec![]);
                    }
                    Flow::Trap => {
                        pc = next;
                        break (BlockEnd::Trap, vec![]);
                    }
                }
                pc = next;
            };
            let end = if kind == BlockEnd::Fallthrough || kind == BlockEnd::Invalid {
                pc.max(b)
            } else {
                pc
            };
            let succs: Vec<Va> = succs
                .into_iter()
                .filter(|t| self.code.contains(*t))
                .collect();
            for &t in &succs {
                queue.push(t);
            }
            blocks.insert(
                b,
                Block {
                    start: b,
                    end,
                    succs,
                    kind,
                },
            );
        }
        let mut blocks: Vec<Block> = blocks.into_values().filter(|b| b.end > b.start).collect();
        blocks.sort_by_key(|b| b.start);
        calls.sort_unstable();
        calls.dedup();
        tail_calls.sort_unstable();
        tail_calls.dedup();
        Explored {
            blocks,
            insn_count: insns,
            calls,
            tail_calls,
            jump_tables,
        }
    }

    /// Reconoce el patrón de jump table de clang/arm64 antes de `br xN`:
    ///
    /// ```text
    /// cmp   wI, #N ; b.hi default          (cota)
    /// adrp  xT, tbl@PAGE ; add xT, xT, tbl@PAGEOFF   (o adr xT, tbl)
    /// adr   xB, base
    /// ldrb  wE, [xT, xI]                   (ldrb/ldrh/ldrsw)
    /// add   xB, xB, xE, lsl #2
    /// br    xB
    /// ```
    fn jump_table(&self, br_at: Va, reg: u8) -> Option<JumpTable> {
        #[derive(Clone, Copy, PartialEq)]
        enum V {
            U,
            Addr(Va),
            Entry {
                table: Va,
                size: u8,
                signed: bool,
            },
            Target {
                base: Va,
                table: Va,
                size: u8,
                signed: bool,
                shift: u8,
            },
        }
        const WINDOW: u64 = 24;
        let first = br_at.saturating_sub(WINDOW * 4);
        let mut regs = [V::U; 32];
        let mut bound: Option<u64> = None;
        let mut pc = first;
        while pc < br_at {
            let Some(w) = self.code.word(pc) else {
                pc += 4;
                continue;
            };
            let s = decode(pc, w);
            if let Op::CmpImm { imm, .. } = s.op {
                // ¿Seguido de b.hi (8) / b.hs (2)?
                if let Some(nw) = self.code.word(pc + 4) {
                    if nw & 0xff00_0010 == 0x5400_0000 {
                        match nw & 0xf {
                            0x8 => bound = Some(imm + 1),
                            0x2 => bound = Some(imm),
                            _ => {}
                        }
                    }
                }
            }
            let g = |r: u8| regs.get(r as usize).copied().unwrap_or(V::U);
            let new = match s.op {
                Op::Adrp { rd, page } => Some((rd, V::Addr(page))),
                Op::Adr { rd, addr } => Some((rd, V::Addr(addr))),
                Op::AddImm { rd, rn, imm } => Some((
                    rd,
                    if let V::Addr(a) = g(rn) {
                        V::Addr(a.wrapping_add(imm))
                    } else {
                        V::U
                    },
                )),
                Op::LoadReg {
                    rt,
                    rn,
                    size,
                    signed,
                    ..
                } => Some((
                    rt,
                    if let V::Addr(t) = g(rn) {
                        V::Entry {
                            table: t,
                            size,
                            signed,
                        }
                    } else {
                        V::U
                    },
                )),
                Op::AddReg { rd, rn, rm, shift } => Some((
                    rd,
                    match (g(rn), g(rm)) {
                        (
                            V::Addr(base),
                            V::Entry {
                                table,
                                size,
                                signed,
                            },
                        )
                        | (
                            V::Entry {
                                table,
                                size,
                                signed,
                            },
                            V::Addr(base),
                        ) => V::Target {
                            base,
                            table,
                            size,
                            signed,
                            shift,
                        },
                        _ => V::U,
                    },
                )),
                _ => None,
            };
            match new {
                Some((rd, v)) => {
                    if let Some(slot) = regs.get_mut(rd as usize) {
                        *slot = v;
                    }
                }
                None => {
                    for r in s.defs.iter() {
                        if let Some(slot) = regs.get_mut(r as usize) {
                            *slot = V::U;
                        }
                    }
                }
            }
            pc += 4;
        }
        let V::Target {
            base,
            table,
            size,
            signed,
            shift,
        } = regs.get(reg as usize).copied()?
        else {
            return None;
        };
        let max = bound.unwrap_or(256).min(4096);
        let mut targets = Vec::new();
        for i in 0..max {
            let ea = table + i * u64::from(size);
            let raw: Option<i64> = match (size, signed) {
                (1, _) => self.code_or_data_u8(ea).map(i64::from),
                (2, false) => self.code_or_data_u16(ea).map(i64::from),
                (2, true) => self.code_or_data_u16(ea).map(|v| i64::from(v as i16)),
                (4, true) => self.code_or_data_u32(ea).map(|v| i64::from(v as i32)),
                (4, false) => self.code_or_data_u32(ea).map(i64::from),
                _ => None,
            };
            let Some(raw) = raw else { break };
            let t = base.wrapping_add_signed(raw.wrapping_shl(u32::from(shift)));
            if !self.code.contains(t) {
                if bound.is_some() {
                    return None; // tabla acotada con entradas inválidas: no es lo que creemos
                }
                break;
            }
            targets.push(t);
        }
        if targets.is_empty() {
            return None;
        }
        let mut succs = targets.clone();
        succs.sort_unstable();
        succs.dedup();
        Some(JumpTable {
            branch: br_at,
            table,
            entry_size: size,
            targets: succs,
            bounded: bound.is_some(),
        })
    }

    fn code_or_data_u8(&self, va: Va) -> Option<u8> {
        self.img.read_bytes(va, 1).and_then(|b| b.first().copied())
    }
    fn code_or_data_u16(&self, va: Va) -> Option<u16> {
        self.img
            .read_bytes(va, 2)
            .and_then(|b| Some(u16::from_le_bytes([*b.first()?, *b.get(1)?])))
    }
    fn code_or_data_u32(&self, va: Va) -> Option<u32> {
        self.img.read_u32(va)
    }
}

fn is_invalid_insn(w: u32) -> bool {
    // udf / bytes nulos dentro de un flujo: se trata como fin.
    w == 0
}

/// Semillas con su origen (la de mayor prioridad gana).
pub type Seeds = BTreeMap<Va, FuncSource>;

pub fn add_seed(seeds: &mut Seeds, va: Va, src: FuncSource) {
    seeds
        .entry(va)
        .and_modify(|s| *s = (*s).min(src))
        .or_insert(src);
}

/// Descubre todas las funciones a partir de las semillas.
pub fn discover(
    ex: &mut Explorer,
    mut seeds: Seeds,
    data_ptrs: &[Va],
    diag: &mut Diagnostics,
) -> Vec<(Function, Explored)> {
    seeds.retain(|va, _| ex.code.contains(*va));
    let mut results: HashMap<Va, Explored> = HashMap::new();
    // Los stubs noreturn son la base; las funciones se recalculan en cada ronda.
    let base_noreturn = ex.noreturn.clone();
    for round in 0..8 {
        ex.starts = seeds.keys().copied().collect();
        results.clear();
        let mut new_seeds = Vec::new();
        for &start in seeds.keys() {
            let e = ex.explore(start);
            for &c in &e.calls {
                if ex.code.contains(c) && !ex.stubs.contains(&c) && !seeds.contains_key(&c) {
                    new_seeds.push((c, FuncSource::Call));
                }
            }
            for &t in &e.tail_calls {
                if ex.code.contains(t) && !seeds.contains_key(&t) {
                    new_seeds.push((t, FuncSource::TailCall));
                }
            }
            results.insert(start, e);
        }
        // noreturn: una función retorna si algún bloque retorna (o salta a un
        // destino desconocido) o hace tail call a algo que retorna. Punto fijo.
        let mut nr = base_noreturn.clone();
        loop {
            let mut grew = false;
            for (&start, e) in &results {
                if nr.contains(&start) {
                    continue;
                }
                let returns = e.blocks.iter().any(|b| {
                    matches!(
                        b.kind,
                        BlockEnd::Return | BlockEnd::IndirectJump | BlockEnd::Invalid
                    )
                }) || e.tail_calls.iter().any(|t| !nr.contains(t));
                if !returns {
                    nr.insert(start);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        let changed = nr != ex.noreturn;
        ex.noreturn = nr;
        if new_seeds.is_empty() && !changed {
            break;
        }
        for (va, src) in new_seeds {
            add_seed(&mut seeds, va, src);
        }
        if round == 7 {
            diag.warn(
                "functions",
                "la detección de funciones no convergió en 8 rondas",
            );
        }
    }

    // Huecos: punteros de datos hacia código y prólogos tras un terminador.
    let covered = covered_set(&results);
    let mut extra = Vec::new();
    for &p in data_ptrs {
        if ex.code.contains(p) && !seeds.contains_key(&p) && !covered.contains(&p) {
            extra.push((p, FuncSource::DataPointer));
        }
    }
    for r in &ex.code.ranges {
        let mut pc = r.start;
        let mut prev_terminal = true;
        while pc < r.end {
            if covered.contains(&pc) {
                prev_terminal = true;
                pc += 4;
                continue;
            }
            let Some(w) = ex.code.word(pc) else { break };
            if is_padding(w) {
                prev_terminal = true;
            } else {
                if prev_terminal && looks_like_prologue(w) && !seeds.contains_key(&pc) {
                    extra.push((pc, FuncSource::Prologue));
                }
                prev_terminal = !decode(pc, w).flow.falls_through();
            }
            pc += 4;
        }
    }
    if !extra.is_empty() {
        for (va, src) in extra {
            add_seed(&mut seeds, va, src);
        }
        ex.starts = seeds.keys().copied().collect();
        // Una ronda más con las semillas nuevas (y sus llamadas).
        for _ in 0..3 {
            let mut more = Vec::new();
            for &start in seeds.keys() {
                if results.contains_key(&start) {
                    continue;
                }
                let e = ex.explore(start);
                for &c in e.calls.iter().chain(e.tail_calls.iter()) {
                    if ex.code.contains(c) && !ex.stubs.contains(&c) && !seeds.contains_key(&c) {
                        more.push(c);
                    }
                }
                results.insert(start, e);
            }
            if more.is_empty() {
                break;
            }
            for c in more {
                add_seed(&mut seeds, c, FuncSource::Call);
            }
            ex.starts = seeds.keys().copied().collect();
        }
        // Reexplorar todo con el conjunto final de inicios (tail calls coherentes).
        results = seeds.keys().map(|&s| (s, ex.explore(s))).collect();
    }

    let mut out: Vec<(Function, Explored)> = seeds
        .iter()
        .filter_map(|(&start, &source)| {
            let e = results.remove(&start)?;
            let end = e.blocks.iter().map(|b| b.end).max().unwrap_or(start);
            let f = Function {
                start,
                end,
                name: String::new(),
                source,
                blocks: e.blocks.clone(),
                insn_count: e.insn_count,
                noreturn: ex.noreturn.contains(&start),
                thunk_to: None,
                callees: vec![],
                jump_tables: e.jump_tables.clone(),
                objc_method: None,
            };
            Some((f, e))
        })
        .collect();
    out.sort_by_key(|(f, _)| f.start);
    resolve_thunks(&mut out);
    out
}

fn covered_set(results: &HashMap<Va, Explored>) -> HashSet<Va> {
    let mut s = HashSet::new();
    for e in results.values() {
        for b in &e.blocks {
            let mut a = b.start;
            while a < b.end {
                s.insert(a);
                a += 4;
            }
        }
    }
    s
}

/// Marca thunks (`b destino` como única instrucción) y sigue la cadena.
fn resolve_thunks(funcs: &mut [(Function, Explored)]) {
    let direct: HashMap<Va, Va> = funcs
        .iter()
        .filter(|(f, e)| e.insn_count == 1 && f.blocks.len() == 1 && e.tail_calls.len() == 1)
        .filter_map(|(f, e)| Some((f.start, *e.tail_calls.first()?)))
        .collect();
    for (f, _) in funcs.iter_mut() {
        let Some(&mut_t) = direct.get(&f.start) else {
            continue;
        };
        let mut t = mut_t;
        let mut seen = HashSet::new();
        while let Some(&n) = direct.get(&t) {
            if !seen.insert(t) || seen.len() > 32 {
                break;
            }
            t = n;
        }
        f.thunk_to = Some(t);
    }
}
