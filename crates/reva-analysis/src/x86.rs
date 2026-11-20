//! Análisis x86 / x86-64 (Mach-O x86_64, ELF de PC, PE de Windows).
//!
//! Más sencillo que el de ARM64 pero completo para navegar: funciones desde
//! símbolos/exports/entry/`.pdata`/function starts y por llamadas directas,
//! bloques y CFG por descenso recursivo, xrefs de llamadas/saltos y de memoria
//! (RIP-relativa → strings y datos), stubs de imports (`jmp [rip+x]`/IAT) y
//! llamadas indirectas a imports (`call [rip+x]`).

use crate::model::{Block, BlockEnd, FuncSource, Function, Stub, StubKind, Xref, XrefKind};
use crate::{strings, Analysis, Coverage};
use reva_arch::x86::{decode, XFlow, XInsn};
use reva_core::{Arch, Va};
use reva_macho::symbols::SymbolKind;
use reva_macho::{MachO, Ptr};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

const MAX_INSNS: usize = 200_000;

struct Code<'a> {
    ranges: Vec<(Va, Va, &'a [u8])>,
}

impl<'a> Code<'a> {
    fn new(img: &MachO<'a>) -> Self {
        let mut ranges = Vec::new();
        for s in img.sections().filter(|s| s.has_code() && !s.is_zerofill()) {
            let len = img.readable_len(s.addr, s.size);
            if let Some(b) = img.read_bytes(s.addr, len) {
                ranges.push((s.addr, s.addr + len, b));
            }
        }
        ranges.sort_by_key(|r| r.0);
        Code { ranges }
    }
    fn contains(&self, va: Va) -> bool {
        self.ranges.iter().any(|r| va >= r.0 && va < r.1)
    }
    fn end_of(&self, va: Va) -> Option<Va> {
        self.ranges
            .iter()
            .find(|r| va >= r.0 && va < r.1)
            .map(|r| r.1)
    }
    fn bytes(&self, va: Va) -> Option<&'a [u8]> {
        let r = self.ranges.iter().find(|r| va >= r.0 && va < r.1)?;
        let off = (va - r.0) as usize;
        r.2.get(off..(off + 16).min(r.2.len()))
    }
    fn insn(&self, va: Va, is64: bool) -> Option<XInsn> {
        decode(va, self.bytes(va)?, is64)
    }
}

/// Decodifica una instrucción x86 del binario (para el listado).
pub fn insn_at(img: &MachO, va: Va) -> Option<XInsn> {
    let is64 = img.arch() == Arch::X86_64;
    let n = img.readable_len(va, 16);
    decode(va, img.read_bytes(va, n)?, is64)
}

fn import_at(img: &MachO, slot: Va) -> Option<String> {
    match img.ptr(slot) {
        Ptr::Import { name, .. } => Some(name),
        _ => None,
    }
}

pub fn analyze(img: &MachO, a: &mut Analysis) {
    let is64 = img.arch() == Arch::X86_64;
    let code = Code::new(img);

    // ---------- stubs: `jmp [mem]` cuyo destino es un import ----------
    let mut stubs: Vec<Stub> = Vec::new();
    for s in img.sections().filter(|s| s.has_code()) {
        let len = img.readable_len(s.addr, s.size);
        let mut pc = s.addr;
        while pc < s.addr + len {
            let Some(i) = code.insn(pc, is64) else {
                pc += 1;
                continue;
            };
            if i.flow == XFlow::IndirectJump {
                if let Some(name) = i.mem.and_then(|m| import_at(img, m)) {
                    // Si va precedido de endbr64 (IBT), el stub empieza ahí.
                    let start = if pc >= 4 && img.read_u32(pc - 4) == Some(0xfa1e_0ff3) {
                        pc - 4
                    } else {
                        pc
                    };
                    stubs.push(Stub {
                        address: start,
                        size: pc + u64::from(i.len) - start,
                        kind: StubKind::Import,
                        name,
                        selector: None,
                        got: i.mem,
                    });
                }
            }
            pc += u64::from(i.len.max(1));
        }
    }
    stubs.sort_by_key(|s| s.address);
    stubs.dedup_by_key(|s| s.address);
    let stub_at: HashMap<Va, String> = stubs.iter().map(|s| (s.address, s.name.clone())).collect();

    // ---------- semillas ----------
    let mut seeds: BTreeMap<Va, FuncSource> = BTreeMap::new();
    let add = |va: Va, src: FuncSource, seeds: &mut BTreeMap<Va, FuncSource>| {
        if code.contains(va) && !stub_at.contains_key(&va) {
            seeds.entry(va).or_insert(src);
        }
    };
    if let Some(e) = img.entry {
        add(e, FuncSource::Entry, &mut seeds);
    }
    for s in &img.symbols {
        if matches!(s.kind, SymbolKind::Local | SymbolKind::External) && !s.name.is_empty() {
            add(s.address, FuncSource::Symbol, &mut seeds);
        }
    }
    for e in &img.exports {
        if let Some(x) = e.address {
            add(x, FuncSource::Export, &mut seeds);
        }
    }
    for &f in &img.function_starts {
        add(f, FuncSource::FunctionStarts, &mut seeds);
    }
    // Punteros a código en datos (relocaciones).
    for (&from, &to) in &img.relocs {
        if !code.contains(from) && code.contains(to) {
            add(to, FuncSource::DataPointer, &mut seeds);
        }
    }

    // ---------- exploración ----------
    let mut funcs: BTreeMap<Va, Function> = BTreeMap::new();
    let mut xrefs: Vec<Xref> = Vec::new();
    let mut queue: VecDeque<(Va, FuncSource)> = seeds.iter().map(|(&a, &s)| (a, s)).collect();
    let mut known: BTreeSet<Va> = seeds.keys().copied().collect();
    let mut total = 0usize;
    let mut local_jumps: HashMap<Va, Va> = HashMap::new();
    while let Some((start, src)) = queue.pop_front() {
        if funcs.contains_key(&start) || total > 5_000_000 {
            continue;
        }
        // Límite: la siguiente función conocida.
        let limit = known
            .range(start + 1..)
            .next()
            .copied()
            .or_else(|| code.end_of(start))
            .unwrap_or(start + 0x10000);
        let mut insns: BTreeMap<Va, XInsn> = BTreeMap::new();
        let mut leaders: BTreeSet<Va> = BTreeSet::from([start]);
        let mut work = vec![start];
        let mut callees: Vec<Va> = Vec::new();
        while let Some(mut pc) = work.pop() {
            loop {
                if insns.contains_key(&pc) || insns.len() >= MAX_INSNS || !code.contains(pc) {
                    break;
                }
                let Some(i) = code.insn(pc, is64) else { break };
                let next = pc + u64::from(i.len);
                if let Some(m) = i.mem {
                    match i.flow {
                        XFlow::IndirectCall | XFlow::IndirectJump => {
                            if let Some(n) = import_at(img, m) {
                                a.indirect_names.insert(pc, n);
                            }
                            xrefs.push(Xref {
                                from: pc,
                                to: m,
                                kind: XrefKind::Read,
                            });
                        }
                        _ => xrefs.push(Xref {
                            from: pc,
                            to: m,
                            kind: if i.is_lea {
                                XrefKind::AddrOf
                            } else {
                                XrefKind::Read
                            },
                        }),
                    }
                }
                let flow = i.flow;
                insns.insert(pc, i);
                match flow {
                    XFlow::Seq => pc = next,
                    XFlow::Call(t) => {
                        xrefs.push(Xref {
                            from: pc,
                            to: t,
                            kind: XrefKind::Call,
                        });
                        if code.contains(t) {
                            callees.push(t);
                            if !stub_at.contains_key(&t) && known.insert(t) {
                                queue.push_back((t, FuncSource::Call));
                            }
                        }
                        pc = next;
                    }
                    XFlow::CondJump(t) => {
                        xrefs.push(Xref {
                            from: pc,
                            to: t,
                            kind: XrefKind::CondJump,
                        });
                        if t >= start && t < limit {
                            leaders.insert(t);
                            work.push(t);
                        }
                        leaders.insert(next);
                        pc = next;
                    }
                    XFlow::Jump(t) => {
                        if t >= start && t < limit {
                            xrefs.push(Xref {
                                from: pc,
                                to: t,
                                kind: XrefKind::Jump,
                            });
                            leaders.insert(t);
                            work.push(t);
                        } else {
                            xrefs.push(Xref {
                                from: pc,
                                to: t,
                                kind: XrefKind::TailCall,
                            });
                            if code.contains(t) {
                                callees.push(t);
                                if !stub_at.contains_key(&t) && known.insert(t) {
                                    queue.push_back((t, FuncSource::TailCall));
                                }
                            }
                        }
                        break;
                    }
                    XFlow::IndirectJump => {
                        // `jmp [rip+got]` hacia una función local (PLT de símbolo propio).
                        if let Some(t) = insns
                            .get(&pc)
                            .and_then(|x| x.mem)
                            .and_then(|m| img.ptr(m).addr())
                            .filter(|t| code.contains(*t))
                        {
                            xrefs.push(Xref {
                                from: pc,
                                to: t,
                                kind: XrefKind::TailCall,
                            });
                            callees.push(t);
                            local_jumps.insert(pc, t);
                            if !stub_at.contains_key(&t) && known.insert(t) {
                                queue.push_back((t, FuncSource::TailCall));
                            }
                        }
                        break;
                    }
                    XFlow::Return | XFlow::Trap => break,
                    XFlow::IndirectCall => pc = next,
                }
            }
        }
        if insns.is_empty() {
            continue;
        }
        total += insns.len();
        // Bloques a partir de los líderes.
        let addrs: Vec<Va> = insns.keys().copied().collect();
        let mut blocks: Vec<Block> = Vec::new();
        let mut i = 0;
        while i < addrs.len() {
            let Some(&bstart) = addrs.get(i) else { break };
            let mut j = i;
            while let Some(&pc) = addrs.get(j) {
                let Some(ins) = insns.get(&pc) else { break };
                let next = pc + u64::from(ins.len);
                let ends = !matches!(ins.flow, XFlow::Seq | XFlow::Call(_) | XFlow::IndirectCall)
                    || leaders.contains(&next)
                    || addrs.get(j + 1) != Some(&next);
                if ends {
                    let (kind, succs) = match ins.flow {
                        XFlow::CondJump(t) => (BlockEnd::CondJump, vec![t, next]),
                        XFlow::Jump(t) if t >= start && t < limit => (BlockEnd::Jump, vec![t]),
                        XFlow::Jump(_) => (BlockEnd::TailCall, vec![]),
                        XFlow::Return => (BlockEnd::Return, vec![]),
                        XFlow::Trap => (BlockEnd::Trap, vec![]),
                        XFlow::IndirectJump => (BlockEnd::IndirectJump, vec![]),
                        _ if insns.contains_key(&next) => (BlockEnd::Fallthrough, vec![next]),
                        _ => (BlockEnd::Invalid, vec![]),
                    };
                    let succs: Vec<Va> = succs
                        .into_iter()
                        .filter(|s| insns.contains_key(s))
                        .collect();
                    blocks.push(Block {
                        start: bstart,
                        end: next,
                        succs,
                        kind,
                    });
                    i = j + 1;
                    break;
                }
                j += 1;
            }
            if j >= addrs.len() {
                break;
            }
        }
        let end = blocks.iter().map(|b| b.end).max().unwrap_or(start + 1);
        callees.sort_unstable();
        callees.dedup();
        let name = img
            .symbol_name_at(start)
            .map(str::to_string)
            .unwrap_or_else(|| format!("sub_{start:X}"));
        let first_jump = insns
            .iter()
            .find(|(_, x)| !x.mnemonic.starts_with("endbr") && x.mnemonic != "nop")
            .map(|(&p, x)| (p, x.flow));
        let thunk_to = match first_jump {
            Some((_, XFlow::Jump(t))) if !(t >= start && t < limit) => Some(t),
            Some((p, XFlow::IndirectJump)) => local_jumps.get(&p).copied(),
            _ => None,
        };
        funcs.insert(
            start,
            Function {
                start,
                end,
                name,
                source: src,
                blocks,
                insn_count: insns.len(),
                noreturn: false,
                thunk_to,
                callees,
                jump_tables: vec![],
                objc_method: None,
            },
        );
    }

    // Nombres de imports en llamadas a stubs.
    for s in &stubs {
        a.names.insert(s.address, s.name.clone());
    }
    let mut funcs: Vec<Function> = funcs.into_values().collect();
    let sym_names: HashMap<Va, String> = funcs
        .iter()
        .filter(|f| !f.name.starts_with("sub_"))
        .map(|f| (f.start, f.name.clone()))
        .collect();
    for (&pc, t) in &local_jumps {
        if let Some(n) = sym_names.get(t) {
            a.indirect_names.insert(pc, n.clone());
        }
    }
    for f in funcs.iter_mut() {
        if let Some(t) = f.thunk_to {
            if f.name.starts_with("sub_") {
                if let Some(n) = stub_at
                    .get(&t)
                    .cloned()
                    .or_else(|| sym_names.get(&t).cloned())
                {
                    f.name = format!("j_{n}");
                }
            }
        }
        a.names.insert(f.start, f.name.clone());
    }

    // Strings y referencias de datos.
    a.strings = strings::extract(img);
    for (i, s) in a.strings.iter().enumerate() {
        a.string_by_addr.insert(s.address, i);
    }
    for s in &img.symbols {
        if s.address != 0 && !s.name.is_empty() {
            a.names.entry(s.address).or_insert_with(|| s.name.clone());
        }
    }
    for (&from, &to) in &img.relocs {
        xrefs.push(Xref {
            from,
            to,
            kind: XrefKind::DataPtr,
        });
    }
    xrefs.sort_unstable_by_key(|x| (x.to, x.from, x.kind));
    xrefs.dedup();
    a.xrefs_from = xrefs.clone();
    a.xrefs_from
        .sort_unstable_by_key(|x| (x.from, x.to, x.kind));
    a.xrefs = xrefs;

    // Cobertura (bytes de código cubiertos por funciones).
    let code_bytes: u64 = code.ranges.iter().map(|r| r.1 - r.0).sum();
    let mut covered: HashSet<Va> = HashSet::new();
    let mut analyzed = 0u64;
    for f in &funcs {
        for b in &f.blocks {
            if covered.insert(b.start) {
                analyzed += b.end - b.start;
            }
        }
    }
    a.coverage = Coverage {
        code_bytes,
        analyzed_bytes: analyzed.min(code_bytes),
        padding_bytes: 0,
        holes: vec![],
    };
    a.stubs = stubs;
    a.func_by_start = funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.start, i))
        .collect();
    a.functions = funcs;
}
