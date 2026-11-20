//! Propagación de valores por función (dataflow hacia delante con *meet* en
//! las uniones). Produce:
//!
//! * referencias a datos (`adrp+add`, `adrp+ldr`, `adr`, `ldr` literal, `str`);
//! * llamadas indirectas resueltas (`blr x8` con `x8` conocido);
//! * llamadas `objc_msgSend` resueltas a `-[Clase selector]` y a su IMP,
//!   siguiendo `self`, `[super …]`, `[X alloc]`, `[[X alloc] init]` y
//!   el implementador único cuando el receptor es desconocido.

use crate::model::{Function, MsgSend, Receiver, Xref, XrefKind};
use reva_arch::arm64::{decode, Flow, Op, RegSet};
use reva_core::Va;
use reva_macho::objc::ObjcMetadata;
use reva_macho::{MachO, Ptr};
use std::collections::{HashMap, HashSet};

/// Métodos de instancia, métodos de clase y superclase de una clase.
type ClassMethods = (HashMap<String, Va>, HashMap<String, Va>, Option<u32>);

/// Índice de métodos ObjC para resolver envíos de mensajes.
pub struct ObjcIndex {
    names: Vec<String>,
    ids: HashMap<String, u32>,
    /// clase → (instancia sel→imp, clase sel→imp, superclase)
    classes: HashMap<u32, ClassMethods>,
    /// dirección de class_t local → id
    class_addr: HashMap<Va, u32>,
    /// metaclases locales → id
    meta_addr: HashMap<Va, u32>,
    /// selector → implementadores (clase, es_meta, imp)
    implementors: HashMap<String, Vec<(u32, bool, Va)>>,
    /// IMP → (clase, es_meta)
    pub imp_owner: HashMap<Va, (u32, bool)>,
    /// clase → offset → nombre del ivar
    ivars: HashMap<u32, HashMap<u32, String>>,
}

impl ObjcIndex {
    pub fn new(objc: &ObjcMetadata) -> Self {
        let mut ix = ObjcIndex {
            names: vec![],
            ids: HashMap::new(),
            classes: HashMap::new(),
            class_addr: HashMap::new(),
            meta_addr: HashMap::new(),
            implementors: HashMap::new(),
            imp_owner: HashMap::new(),
            ivars: HashMap::new(),
        };
        for c in &objc.classes {
            let id = ix.intern(&c.name);
            let sup = c.superclass.as_deref().map(|s| ix.intern(s));
            let inst: HashMap<String, Va> = c
                .instance_methods
                .iter()
                .filter_map(|m| Some((m.name.clone(), m.imp?)))
                .collect();
            let cls: HashMap<String, Va> = c
                .class_methods
                .iter()
                .filter_map(|m| Some((m.name.clone(), m.imp?)))
                .collect();
            ix.classes.insert(id, (inst, cls, sup));
            let iv: HashMap<u32, String> = c
                .ivars
                .iter()
                .filter_map(|i| Some((i.offset?, i.name.clone())))
                .collect();
            ix.ivars.insert(id, iv);
            ix.class_addr.insert(c.address, id);
            if let Some(m) = c.metaclass_address {
                ix.meta_addr.insert(m, id);
            }
        }
        // Las categorías sustituyen/añaden métodos (como hace el runtime al cargar).
        for cat in &objc.categories {
            let id = ix.intern(&cat.class_name);
            let entry = ix
                .classes
                .entry(id)
                .or_insert_with(|| (HashMap::new(), HashMap::new(), None));
            for m in &cat.instance_methods {
                if let Some(imp) = m.imp {
                    entry.0.insert(m.name.clone(), imp);
                }
            }
            for m in &cat.class_methods {
                if let Some(imp) = m.imp {
                    entry.1.insert(m.name.clone(), imp);
                }
            }
        }
        let mut impls: Vec<(String, u32, bool, Va)> = Vec::new();
        for (&id, (inst, cls, _)) in &ix.classes {
            impls.extend(inst.iter().map(|(s, &imp)| (s.clone(), id, false, imp)));
            impls.extend(cls.iter().map(|(s, &imp)| (s.clone(), id, true, imp)));
        }
        for (sel, id, meta, imp) in impls {
            ix.implementors
                .entry(sel)
                .or_default()
                .push((id, meta, imp));
            ix.imp_owner.insert(imp, (id, meta));
        }
        // Las categorías también son dueñas de sus IMPs (aunque estén sustituidas).
        for cat in &objc.categories {
            if let Some(&id) = ix.ids.get(&cat.class_name) {
                for (k, m) in cat.all_methods() {
                    if let Some(imp) = m.imp {
                        ix.imp_owner.entry(imp).or_insert((id, k == '+'));
                    }
                }
            }
        }
        for c in &objc.classes {
            if let Some(&id) = ix.ids.get(&c.name) {
                for (k, m) in c.all_methods() {
                    if let Some(imp) = m.imp {
                        ix.imp_owner.entry(imp).or_insert((id, k == '+'));
                    }
                }
            }
        }
        ix
    }

    pub fn intern(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.ids.get(s) {
            return i;
        }
        let i = self.names.len() as u32;
        self.names.push(s.to_string());
        self.ids.insert(s.to_string(), i);
        i
    }

    pub fn name(&self, id: u32) -> &str {
        self.names
            .get(id as usize)
            .map(String::as_str)
            .unwrap_or("?")
    }

    fn superclass(&self, id: u32) -> Option<u32> {
        self.classes.get(&id).and_then(|c| c.2)
    }

    /// Ivar en `offset` de la clase `id` (o de sus superclases locales).
    fn ivar(&self, id: u32, offset: i64) -> Option<(u32, &str)> {
        let off = u32::try_from(offset).ok()?;
        let mut cur = Some(id);
        for _ in 0..64 {
            let c = cur?;
            if let Some(n) = self.ivars.get(&c).and_then(|m| m.get(&off)) {
                return Some((c, n.as_str()));
            }
            cur = self.superclass(c);
        }
        None
    }

    /// Busca `sel` desde `id` subiendo por la jerarquía. Devuelve (clase dueña, IMP).
    fn lookup(&self, id: u32, sel: &str, meta: bool) -> Option<(u32, Va)> {
        let mut cur = Some(id);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let (inst, cls, sup) = self.classes.get(&c)?;
            let table = if meta { cls } else { inst };
            if let Some(&imp) = table.get(sel) {
                return Some((c, imp));
            }
            cur = *sup;
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Val {
    Unknown,
    Imm(u64),
    /// Dirección; `src` = instrucción `adrp` que originó la página (0 si ninguna).
    Addr {
        v: u64,
        src: Va,
    },
    /// Puntero importado (id en el interner de imports).
    Import(u32),
    SelfObj {
        cls: u32,
        meta: bool,
    },
    ClassObj(u32),
    Instance(u32),
}

type State = [Val; 31];

/// Resultado del dataflow de una función.
#[derive(Default)]
pub struct FlowResult {
    pub xrefs: Vec<Xref>,
    pub msgsends: Vec<MsgSend>,
    /// `adrp` → dirección final calculada con su `add`/`ldr`.
    pub adrp_pairs: Vec<(Va, Va)>,
    /// `blr`/`br` resueltos → nombre (import) cuando no hay dirección local.
    pub indirect_names: Vec<(Va, String)>,
    pub callees: Vec<Va>,
    /// Accesos a ivars (`self->_x`).
    pub ivar_accesses: Vec<(Va, String)>,
}

/// Datos del binario que necesita el dataflow.
pub struct FlowCtx<'c, 'a> {
    pub img: &'c MachO<'a>,
    pub objc: &'c ObjcIndex,
    /// stub → (nombre, selector si es selector stub)
    pub stubs: &'c HashMap<Va, (String, Option<String>)>,
    pub imports: std::cell::RefCell<(Vec<String>, HashMap<String, u32>)>,
    pub methname_ranges: Vec<(Va, Va)>,
}

impl FlowCtx<'_, '_> {
    fn import_id(&self, name: &str) -> u32 {
        let mut im = self.imports.borrow_mut();
        if let Some(&i) = im.1.get(name) {
            return i;
        }
        let i = im.0.len() as u32;
        im.0.push(name.to_string());
        im.1.insert(name.to_string(), i);
        i
    }

    fn import_name(&self, id: u32) -> String {
        self.imports
            .borrow()
            .0
            .get(id as usize)
            .cloned()
            .unwrap_or_default()
    }

    fn is_methname(&self, a: Va) -> bool {
        self.methname_ranges.iter().any(|&(s, e)| a >= s && a < e)
    }
}

const MSGSEND: &[&str] = &[
    "_objc_msgSend",
    "_objc_msgSend_stret",
    "_objc_msgSend_fpret",
    "_objc_msgSend_fp2ret",
];
const MSGSEND_SUPER: &[&str] = &[
    "_objc_msgSendSuper2",
    "_objc_msgSendSuper",
    "_objc_msgSendSuper2_stret",
];

fn meet(a: &State, b: &State) -> State {
    let mut out = *a;
    for (o, y) in out.iter_mut().zip(b.iter()) {
        if *o != *y {
            *o = Val::Unknown;
        }
    }
    out
}

fn get(st: &State, r: u8) -> Val {
    st.get(r as usize).copied().unwrap_or(Val::Unknown)
}

fn set(st: &mut State, r: u8, v: Val) {
    if let Some(s) = st.get_mut(r as usize) {
        *s = v;
    }
}

fn clobber(st: &mut State, regs: RegSet) {
    for r in regs.iter() {
        set(st, r, Val::Unknown);
    }
}

/// Ejecuta el dataflow sobre `f`. `own_class` = (clase, meta) si es un IMP ObjC.
pub fn run(ctx: &FlowCtx, f: &Function) -> FlowResult {
    let mut res = FlowResult::default();
    if f.blocks.is_empty() {
        return res;
    }
    let own = ctx.objc.imp_owner.get(&f.start).copied();
    let mut entry: State = [Val::Unknown; 31];
    if let Some((cls, meta)) = own {
        entry[0] = Val::SelfObj { cls, meta };
    }
    let index: HashMap<Va, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.start, i))
        .collect();
    let mut preds: Vec<Vec<usize>> = vec![vec![]; f.blocks.len()];
    for (i, b) in f.blocks.iter().enumerate() {
        for s in &b.succs {
            if let Some(v) = index.get(s).and_then(|&j| preds.get_mut(j)) {
                v.push(i);
            }
        }
    }
    let entry_idx = index.get(&f.start).copied().unwrap_or(0);

    // Iteración hasta punto fijo (máx. 8 pasadas).
    let mut out_states: Vec<Option<State>> = vec![None; f.blocks.len()];
    for _ in 0..8 {
        let mut changed = false;
        for (i, b) in f.blocks.iter().enumerate() {
            let input = in_state(i, entry_idx, &entry, &preds, &out_states);
            let mut st = input;
            transfer_block(ctx, f, own, b.start, b.end, &mut st, None);
            if out_states.get(i).copied().flatten() != Some(st) {
                if let Some(o) = out_states.get_mut(i) {
                    *o = Some(st);
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Pasada final emitiendo eventos.
    for (i, b) in f.blocks.iter().enumerate() {
        let mut st = in_state(i, entry_idx, &entry, &preds, &out_states);
        transfer_block(ctx, f, own, b.start, b.end, &mut st, Some(&mut res));
    }
    res.callees.sort_unstable();
    res.callees.dedup();
    res
}

fn in_state(
    i: usize,
    entry_idx: usize,
    entry: &State,
    preds: &[Vec<usize>],
    outs: &[Option<State>],
) -> State {
    let mut acc: Option<State> = if i == entry_idx { Some(*entry) } else { None };
    for &p in preds.get(i).map(Vec::as_slice).unwrap_or(&[]) {
        if let Some(Some(s)) = outs.get(p) {
            acc = Some(match acc {
                Some(a) => meet(&a, s),
                None => *s,
            });
        }
    }
    acc.unwrap_or([Val::Unknown; 31])
}

/// Valor que contiene un puntero leído de `ea`.
fn load_ptr(ctx: &FlowCtx, ea: Va) -> Val {
    match ctx.img.ptr(ea) {
        Ptr::Addr { va, .. } => {
            if let Some(&id) = ctx.objc.class_addr.get(&va) {
                Val::ClassObj(id)
            } else {
                Val::Addr { v: va, src: 0 }
            }
        }
        Ptr::Import { name, .. } => Val::Import(ctx.import_id(&name)),
        Ptr::Null => Val::Imm(0),
        Ptr::Unreadable => Val::Unknown,
    }
}

fn transfer_block(
    ctx: &FlowCtx,
    f: &Function,
    own: Option<(u32, bool)>,
    start: Va,
    end: Va,
    st: &mut State,
    mut out: Option<&mut FlowResult>,
) {
    let mut pc = start;
    while pc < end {
        let Some(w) = ctx.img.read_u32(pc) else { break };
        let s = decode(pc, w);
        let emit = |to: Va, kind: XrefKind, out: &mut Option<&mut FlowResult>| {
            if let Some(o) = out.as_deref_mut() {
                o.xrefs.push(Xref { from: pc, to, kind });
            }
        };
        let pair = |src: Va, to: Va, out: &mut Option<&mut FlowResult>| {
            if src != 0 {
                if let Some(o) = out.as_deref_mut() {
                    o.adrp_pairs.push((src, to));
                }
            }
        };
        match s.op {
            Op::Adrp { rd, page } => set(st, rd, Val::Addr { v: page, src: pc }),
            Op::Adr { rd, addr } => {
                set(st, rd, Val::Addr { v: addr, src: 0 });
                emit(addr, XrefKind::AddrOf, &mut out);
            }
            Op::AddImm { rd, rn, imm } | Op::SubImm { rd, rn, imm } => {
                let sub = matches!(s.op, Op::SubImm { .. });
                let v = match get(st, rn) {
                    Val::Addr { v, src } => {
                        let n = if sub {
                            v.wrapping_sub(imm)
                        } else {
                            v.wrapping_add(imm)
                        };
                        if src != 0 {
                            emit(n, XrefKind::AddrOf, &mut out);
                            pair(src, n, &mut out);
                        }
                        Val::Addr { v: n, src: 0 }
                    }
                    Val::Imm(v) => Val::Imm(if sub {
                        v.wrapping_sub(imm)
                    } else {
                        v.wrapping_add(imm)
                    }),
                    _ if rn == 31 => Val::Unknown,
                    other if imm == 0 => other,
                    _ => Val::Unknown,
                };
                set(st, rd, v);
            }
            Op::Load {
                rt,
                rn,
                offset,
                size,
                simd,
                ..
            } => {
                let base = get(st, rn);
                ivar_access(ctx, pc, base, offset, false, &mut out);
                let v = if let Val::Addr { v: a, src } = base {
                    let ea = a.wrapping_add_signed(offset);
                    emit(ea, XrefKind::Read, &mut out);
                    pair(src, ea, &mut out);
                    match size {
                        8 => load_ptr(ctx, ea),
                        4 => ctx
                            .img
                            .read_u32(ea)
                            .map(|x| Val::Imm(u64::from(x)))
                            .unwrap_or(Val::Unknown),
                        _ => Val::Unknown,
                    }
                } else {
                    Val::Unknown
                };
                if !simd {
                    set(st, rt, v);
                }
                clobber(st, RegSet(s.defs.0 & !RegSet::one(rt).0));
            }
            Op::LoadLit {
                rt,
                addr,
                size,
                simd,
                ..
            } => {
                emit(addr, XrefKind::Read, &mut out);
                if !simd {
                    let v = if size == 8 {
                        load_ptr(ctx, addr)
                    } else {
                        ctx.img
                            .read_u32(addr)
                            .map(|x| Val::Imm(u64::from(x)))
                            .unwrap_or(Val::Unknown)
                    };
                    set(st, rt, v);
                }
            }
            Op::Store { rn, offset, .. } => {
                ivar_access(ctx, pc, get(st, rn), offset, true, &mut out);
                if let Val::Addr { v: a, src } = get(st, rn) {
                    let ea = a.wrapping_add_signed(offset);
                    emit(ea, XrefKind::Write, &mut out);
                    pair(src, ea, &mut out);
                }
                clobber(st, s.defs);
            }
            Op::MovReg { rd, rm } => {
                let v = get(st, rm);
                set(st, rd, v);
            }
            Op::MovImm { rd, imm } => set(st, rd, Val::Imm(imm)),
            Op::MovK { rd, imm16, shift } => {
                let m = !(0xffffu64 << shift);
                let v = match get(st, rd) {
                    Val::Imm(v) => Val::Imm((v & m) | (u64::from(imm16) << shift)),
                    _ => Val::Unknown,
                };
                set(st, rd, v);
            }
            _ => clobber(st, s.defs),
        }

        match s.flow {
            Flow::Call(t) | Flow::Jump(t) if f.contains(t) && matches!(s.flow, Flow::Jump(_)) => {}
            Flow::Call(t) | Flow::Jump(t) => {
                let is_call = matches!(s.flow, Flow::Call(_));
                let ret = handle_call(ctx, own, pc, Some(t), None, st, &mut out);
                emit(
                    t,
                    if is_call {
                        XrefKind::Call
                    } else {
                        XrefKind::TailCall
                    },
                    &mut out,
                );
                if let Some(o) = out.as_deref_mut() {
                    o.callees.push(t);
                }
                if is_call {
                    clobber(st, RegSet::CALL_CLOBBERED);
                    set(st, 0, ret);
                }
            }
            Flow::IndirectCall(r) | Flow::IndirectJump(r) => {
                let is_call = matches!(s.flow, Flow::IndirectCall(_));
                let target = get(st, r);
                let (t, name) = match target {
                    Val::Addr { v, .. } => (Some(v), None),
                    Val::Import(i) => (None, Some(ctx.import_name(i))),
                    _ => (None, None),
                };
                let mut ret = Val::Unknown;
                if t.is_some() || name.is_some() {
                    if let Some(o) = out.as_deref_mut() {
                        if let Some(t) = t {
                            o.xrefs.push(Xref {
                                from: pc,
                                to: t,
                                kind: if is_call {
                                    XrefKind::Call
                                } else {
                                    XrefKind::TailCall
                                },
                            });
                            o.callees.push(t);
                        }
                        if let Some(n) = &name {
                            o.indirect_names.push((pc, n.clone()));
                        }
                    }
                    ret = handle_call(ctx, own, pc, t, name.as_deref(), st, &mut out);
                }
                if is_call {
                    clobber(st, RegSet::CALL_CLOBBERED);
                    set(st, 0, ret);
                }
            }
            Flow::CondJump(t) => emit(t, XrefKind::CondJump, &mut out),
            _ => {}
        }
        pc += 4;
    }
}

fn ivar_access(
    ctx: &FlowCtx,
    pc: Va,
    base: Val,
    offset: i64,
    write: bool,
    out: &mut Option<&mut FlowResult>,
) {
    let (cls, who) = match base {
        Val::SelfObj { cls, meta: false } => (cls, "self"),
        Val::Instance(cls) => (cls, "obj"),
        _ => return,
    };
    if let (Some((owner, name)), Some(o)) = (ctx.objc.ivar(cls, offset), out.as_deref_mut()) {
        let arrow = if write { "  (escritura)" } else { "" };
        o.ivar_accesses.push((
            pc,
            format!("{who}->{name}  [{}]{arrow}", ctx.objc.name(owner)),
        ));
    }
}

/// Nombre del destino: stub o import.
fn target_name<'n>(
    ctx: &'n FlowCtx,
    t: Option<Va>,
    name: Option<&'n str>,
) -> Option<(String, Option<String>)> {
    if let Some(n) = name {
        return Some((n.to_string(), None));
    }
    ctx.stubs.get(&t?).cloned()
}

fn selector_of(ctx: &FlowCtx, v: Val) -> Option<String> {
    match v {
        Val::Addr { v, .. } if ctx.is_methname(v) => ctx.img.cstring(v, 1024),
        Val::Addr { v, .. } => ctx
            .img
            .cstring(v, 1024)
            .filter(|s| !s.is_empty() && s.len() < 512 && !s.contains(' ')),
        _ => None,
    }
}

fn receiver_of(ctx: &FlowCtx, v: Val) -> Receiver {
    match v {
        Val::SelfObj { cls, meta: false } => Receiver::SelfInstance(ctx.objc.name(cls).to_string()),
        Val::SelfObj { cls, meta: true } => Receiver::SelfClass(ctx.objc.name(cls).to_string()),
        Val::ClassObj(c) => Receiver::Class(ctx.objc.name(c).to_string()),
        Val::Instance(c) => Receiver::Instance(ctx.objc.name(c).to_string()),
        Val::Import(i) => {
            let n = ctx.import_name(i);
            match n.strip_prefix("_OBJC_CLASS_$_") {
                Some(c) => Receiver::Class(c.to_string()),
                None => Receiver::Unknown,
            }
        }
        Val::Addr { v, .. } => match ctx.objc.class_addr.get(&v) {
            Some(&c) => Receiver::Class(ctx.objc.name(c).to_string()),
            None => Receiver::Unknown,
        },
        _ => Receiver::Unknown,
    }
}

/// Clasifica el destino de una llamada como envío de mensaje, lo resuelve y
/// devuelve el valor que tendrá `x0` tras la llamada.
fn handle_call(
    ctx: &FlowCtx,
    own: Option<(u32, bool)>,
    pc: Va,
    t: Option<Va>,
    name: Option<&str>,
    st: &State,
    out: &mut Option<&mut FlowResult>,
) -> Val {
    let Some((tname, stub_sel)) = target_name(ctx, t, name) else {
        return Val::Unknown;
    };
    let (sel, receiver) = if let Some(sel) = stub_sel {
        (Some(sel), receiver_of(ctx, get(st, 0)))
    } else if MSGSEND.contains(&tname.as_str()) {
        (selector_of(ctx, get(st, 1)), receiver_of(ctx, get(st, 0)))
    } else if MSGSEND_SUPER.contains(&tname.as_str()) {
        let sup = own
            .and_then(|(c, _)| ctx.objc.superclass(c))
            .map(|s| ctx.objc.name(s).to_string());
        (
            selector_of(ctx, get(st, 1)),
            Receiver::Super(sup.unwrap_or_else(|| "?".into())),
        )
    } else {
        let sel = match tname.as_str() {
            "_objc_alloc" => "alloc",
            "_objc_alloc_init" => "alloc+init",
            "_objc_opt_new" => "new",
            "_objc_opt_class" => "class",
            "_objc_opt_self" => "self",
            "_objc_opt_isKindOfClass" => "isKindOfClass:",
            "_objc_opt_respondsToSelector" => "respondsToSelector:",
            _ => return Val::Unknown,
        };
        (Some(sel.to_string()), receiver_of(ctx, get(st, 0)))
    };
    let Some(sel) = sel else { return Val::Unknown };
    let ret = return_value(ctx, own, &sel, get(st, 0), &receiver);
    let ms = resolve(ctx, own, pc, &sel, receiver);
    if let Some(o) = out.as_deref_mut() {
        if let Some(imp) = ms.imp {
            o.xrefs.push(Xref {
                from: pc,
                to: imp,
                kind: XrefKind::ObjcMsgSend,
            });
            o.callees.push(imp);
        }
        o.msgsends.push(ms);
    }
    ret
}

/// Tipo del objeto devuelto según las convenciones de Cocoa.
fn return_value(
    ctx: &FlowCtx,
    own: Option<(u32, bool)>,
    sel: &str,
    x0: Val,
    receiver: &Receiver,
) -> Val {
    let class_id = |c: &str| ctx.objc.ids.get(c).copied();
    match (sel, receiver) {
        (
            "alloc" | "new" | "alloc+init" | "allocWithZone:",
            Receiver::Class(c) | Receiver::SelfClass(c),
        ) => class_id(c).map(Val::Instance).unwrap_or(Val::Unknown),
        (s, Receiver::Instance(_)) if s.starts_with("init") => x0,
        (s, Receiver::SelfInstance(_)) if s.starts_with("init") => x0,
        (s, Receiver::Super(_)) if s.starts_with("init") => match own {
            Some((c, false)) => Val::SelfObj {
                cls: c,
                meta: false,
            },
            _ => Val::Unknown,
        },
        ("self" | "retain" | "autorelease", _) => x0,
        ("class", Receiver::Instance(c) | Receiver::SelfInstance(c)) => {
            class_id(c).map(Val::ClassObj).unwrap_or(Val::Unknown)
        }
        _ => Val::Unknown,
    }
}

fn resolve(
    ctx: &FlowCtx,
    own: Option<(u32, bool)>,
    pc: Va,
    sel: &str,
    receiver: Receiver,
) -> MsgSend {
    let lookup_sel = if sel == "alloc+init" { "init" } else { sel };
    let (cls, meta) = match &receiver {
        Receiver::SelfInstance(c) | Receiver::Instance(c) => (Some(c.clone()), false),
        Receiver::SelfClass(c) | Receiver::Class(c) => (Some(c.clone()), sel != "alloc+init"),
        Receiver::Super(c) => (Some(c.clone()), own.is_some_and(|o| o.1)),
        Receiver::Unknown => (None, false),
    };
    let mut imp = None;
    let mut by_unique = false;
    let mut label_cls = cls.clone().unwrap_or_else(|| "?".into());
    let mut label_meta = meta;
    if let Some(c) = &cls {
        if let Some(&id) = ctx.objc.ids.get(c) {
            if let Some((owner, i)) = ctx.objc.lookup(id, lookup_sel, meta) {
                imp = Some(i);
                label_cls = ctx.objc.name(owner).to_string();
            }
        }
    } else if let Some(cands) = ctx.objc.implementors.get(sel) {
        let distinct: HashSet<Va> = cands.iter().map(|c| c.2).collect();
        if distinct.len() == 1 {
            if let Some(&(id, m, i)) = cands.first() {
                imp = Some(i);
                by_unique = true;
                label_cls = ctx.objc.name(id).to_string();
                label_meta = m;
            }
        }
    }
    let k = if label_meta { '+' } else { '-' };
    let label = match &receiver {
        Receiver::Super(_) => format!("{k}[super({label_cls}) {sel}]"),
        _ => format!("{k}[{label_cls} {sel}]"),
    };
    MsgSend {
        call: pc,
        selector: sel.to_string(),
        receiver,
        label,
        imp,
        by_unique_impl: by_unique,
    }
}
