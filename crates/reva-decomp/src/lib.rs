//! Decompilador ARM64 → pseudo-C.
//!
//! 1. **Lifting** (`lift`): cada instrucción a RTL sobre registros.
//! 2. **Liveness** por bloque y por instrucción (registros + flags).
//! 3. **Ejecución simbólica** por bloque: sustituye registros por expresiones,
//!    materializa en variables (`vN`, `aN`, `var_X`) solo lo que sigue vivo,
//!    resuelve strings/símbolos/selectores, llamadas con su aridad y
//!    `objc_msgSend` como `[recv sel:arg]`.
//! 4. **Estructuración**: dominadores, post-dominadores y bucles naturales →
//!    `if/else`, `while`, `do/while`, `switch`, `break/continue` y `goto`
//!    solo cuando no hay forma estructurada.

#![allow(clippy::too_many_lines)]
// Los vectores por bloque (`live_in`, `slots`, `preds`…) se dimensionan con el
// número de bloques del grafo y solo se indexan con índices de ese mismo grafo.
#![allow(clippy::indexing_slicing)]

pub mod expr;
pub mod lift;
mod structure;

use expr::{render, Bin, Cmp, Namer, E};
use lift::{Cond, FlagDef, Lifted, Reg, Target, FLAGS, I, R, SP, V0};
use reva_analysis::{Analysis, BlockEnd, Function, StringKind};
use reva_core::Va;
use reva_macho::{Format, MachO, Ptr};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
pub use structure::S;

/// Una línea del pseudo-C (con la dirección de la instrucción que la generó).
#[derive(Debug, Clone, Serialize)]
pub struct DLine {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addr: Option<Va>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Decompiled {
    pub function: Va,
    pub name: String,
    pub signature: String,
    pub lines: Vec<DLine>,
    pub warnings: Vec<String>,
}

impl Decompiled {
    pub fn text(&self) -> String {
        let mut s = String::new();
        for l in &self.lines {
            s.push_str(&l.text);
            s.push('\n');
        }
        s
    }
}

// ---------------------------------------------------------------- llamadas conocidas

/// (aridad fija, variádica, devuelve void)
fn known(name: &str) -> Option<(usize, bool, bool)> {
    let n = name.trim_start_matches('_');
    Some(match n {
        "printf" | "NSLog" | "scanf" | "syslog" => (1, true, n == "NSLog"),
        "sprintf" | "fprintf" | "asprintf" | "sscanf" | "dprintf" | "os_log_impl" => {
            (2, true, false)
        }
        "snprintf" => (3, true, false),
        "open" => (2, true, false),
        "ioctl" | "fcntl" => (2, true, false),
        "strlen"
        | "malloc"
        | "atoi"
        | "atol"
        | "getenv"
        | "puts"
        | "close"
        | "time"
        | "srand"
        | "strdup"
        | "sleep"
        | "usleep"
        | "pthread_mutex_lock"
        | "pthread_mutex_unlock"
        | "CFRetain"
        | "objc_retain"
        | "objc_retainAutoreleasedReturnValue"
        | "objc_autoreleaseReturnValue"
        | "objc_autorelease"
        | "objc_alloc"
        | "objc_alloc_init"
        | "objc_opt_class"
        | "objc_opt_new"
        | "objc_retainAutorelease"
        | "objc_unsafeClaimAutoreleasedReturnValue"
        | "objc_claimAutoreleasedReturnValue"
        | "swift_retain"
        | "swift_bridgeObjectRetain"
        | "objc_getClass"
        | "NSClassFromString"
        | "NSSelectorFromString"
        | "sel_registerName"
        | "objc_autoreleasePoolPop"
        | "dlerror"
        | "fclose"
        | "isatty"
        | "toupper"
        | "tolower"
        | "isalpha"
        | "isdigit"
        | "arc4random_uniform" => (1, false, false),
        "free"
        | "objc_release"
        | "swift_release"
        | "swift_bridgeObjectRelease"
        | "CFRelease"
        | "exit"
        | "_exit"
        | "objc_end_catch"
        | "swift_unknownObjectRelease" => (1, false, true),
        "abort"
        | "__stack_chk_fail"
        | "objc_autoreleasePoolPush"
        | "arc4random"
        | "rand"
        | "getpid"
        | "getppid"
        | "fork"
        | "objc_terminate" => (
            0,
            false,
            matches!(n, "abort" | "__stack_chk_fail" | "objc_terminate"),
        ),
        "strcmp"
        | "strcpy"
        | "strcat"
        | "strstr"
        | "strchr"
        | "strrchr"
        | "calloc"
        | "realloc"
        | "fopen"
        | "dlopen"
        | "dlsym"
        | "SecItemCopyMatching"
        | "SecItemAdd"
        | "SecItemUpdate"
        | "objc_storeStrong"
        | "objc_getProperty"
        | "objc_loadWeakRetained"
        | "objc_initWeak"
        | "objc_storeWeak"
        | "objc_copyWeak"
        | "objc_moveWeak"
        | "dispatch_once"
        | "dispatch_async"
        | "dispatch_after"
        | "kill"
        | "access"
        | "stat"
        | "lstat"
        | "rename"
        | "link"
        | "symlink"
        | "signal"
        | "fputs"
        | "strtod"
        | "objc_setProperty_nonatomic"
        | "objc_msgSendSuper2"
        | "swift_allocObject"
        | "swift_once" => (
            2,
            false,
            matches!(
                n,
                "objc_storeStrong"
                    | "dispatch_once"
                    | "dispatch_async"
                    | "objc_storeWeak"
                    | "objc_copyWeak"
                    | "objc_moveWeak"
            ),
        ),
        "memcpy"
        | "memmove"
        | "memset"
        | "memcmp"
        | "strncmp"
        | "strncpy"
        | "strncat"
        | "read"
        | "write"
        | "strtol"
        | "strtoul"
        | "bzero_s"
        | "mmap_s"
        | "lseek"
        | "connect"
        | "bind"
        | "socket"
        | "fgets"
        | "setenv"
        | "objc_setProperty"
        | "objc_setProperty_atomic"
        | "pthread_create_s"
        | "CC_SHA256"
        | "CC_SHA1"
        | "CC_MD5"
        | "dispatch_semaphore_wait_s" => (3, false, false),
        "bzero" => (2, false, true),
        "fread" | "fwrite" | "ptrace" | "pthread_create" | "send" | "recv" | "qsort" => {
            (4, false, n == "qsort")
        }
        "sysctl" | "mmap" => (6, false, false),
        "CCCrypt" => (8, false, false),
        _ => return None,
    })
}

fn count_format_args(fmt: &str) -> usize {
    let b = fmt.as_bytes();
    let mut i = 0;
    let mut n = 0;
    while i < b.len() {
        if b.get(i) == Some(&b'%') {
            i += 1;
            if b.get(i) == Some(&b'%') {
                i += 1;
                continue;
            }
            while let Some(&c) = b.get(i) {
                if c == b'*' {
                    n += 1;
                }
                if c.is_ascii_alphabetic()
                    && !matches!(c, b'l' | b'h' | b'q' | b'j' | b'z' | b't' | b'L')
                {
                    n += 1;
                    i += 1;
                    break;
                }
                if c == b'@' {
                    n += 1;
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    n.min(16)
}

fn c_escape(s: &str) -> String {
    let mut o = String::new();
    for ch in s.chars().take(200) {
        match ch {
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\x{:02x}", c as u32)),
            c => o.push(c),
        }
    }
    if s.chars().count() > 200 {
        o.push_str("...");
    }
    o
}

// ---------------------------------------------------------------- contexto

pub(crate) struct Ctx<'c, 'a> {
    pub img: &'c MachO<'a>,
    pub an: &'c Analysis,
    arity_cache: RefCell<HashMap<Va, usize>>,
    in_progress: RefCell<HashSet<Va>>,
}

impl<'c, 'a> Ctx<'c, 'a> {
    fn cname(&self, va: Va) -> Option<String> {
        let raw = self.an.display_name(va)?;
        Some(self.clean(raw))
    }
    fn clean(&self, raw: &str) -> String {
        if self.img.format == Format::MachO && raw.starts_with('_') && !raw.starts_with("_$") {
            raw.get(1..).unwrap_or(raw).to_string()
        } else {
            raw.to_string()
        }
    }
    fn stub_name(&self, va: Va) -> Option<&str> {
        self.an
            .stubs
            .iter()
            .find(|s| s.address == va)
            .map(|s| s.name.as_str())
    }

    /// Aridad de una función interna: registros x0..x7 vivos a la entrada.
    fn internal_arity(&self, va: Va) -> usize {
        if let Some(&n) = self.arity_cache.borrow().get(&va) {
            return n;
        }
        if !self.in_progress.borrow_mut().insert(va) || self.in_progress.borrow().len() > 3 {
            return 0;
        }
        let n = self.an.function(va).map_or(0, |f| {
            let g = Graph::build(self, f);
            let live = g.liveness(self);
            live.live_in.first().map_or(0, |s| {
                (0..8u8)
                    .rev()
                    .find(|r| s.contains(r))
                    .map_or(0, |r| r as usize + 1)
            })
        });
        self.in_progress.borrow_mut().remove(&va);
        self.arity_cache.borrow_mut().insert(va, n);
        n
    }

    /// (aridad de registros, variádica, void, nombre visible)
    fn call_info(&self, t: &Target, pc: Va) -> (Option<usize>, bool, bool, Option<String>) {
        match t {
            Target::Direct(va) => {
                if let Some(n) = self.stub_name(*va) {
                    let k = known(n);
                    let nm = self.clean(self.an.display_name(*va).unwrap_or(n));
                    if n.contains("objc_msgSend") {
                        return (None, false, false, Some(nm));
                    }
                    return match k {
                        Some((a, v, void)) => (Some(a), v, void, Some(nm)),
                        None => (None, false, false, Some(nm)),
                    };
                }
                if let Some(f) = self.an.function(*va) {
                    let target = f.thunk_to.unwrap_or(*va);
                    if let Some(n) = self.stub_name(target) {
                        let k = known(n);
                        return (
                            k.map(|k| k.0),
                            k.is_some_and(|k| k.1),
                            k.is_some_and(|k| k.2),
                            self.cname(*va),
                        );
                    }
                    return (
                        Some(self.internal_arity(*va)),
                        false,
                        false,
                        self.cname(*va),
                    );
                }
                (None, false, false, self.cname(*va))
            }
            Target::Indirect(_) => {
                let n = self.an.indirect_names.get(&pc).cloned();
                let k = n.as_deref().and_then(known);
                (
                    k.map(|k| k.0),
                    k.is_some_and(|k| k.1),
                    k.is_some_and(|k| k.2),
                    n.map(|x| self.clean(&x)),
                )
            }
        }
    }
}

impl Namer for Ctx<'_, '_> {
    fn addr(&self, v: u64) -> Option<String> {
        if v < 0x100 {
            return None;
        }
        if let Some(s) = self.an.string_at(v) {
            return Some(match s.kind {
                StringKind::CFString => format!("@\"{}\"", c_escape(&s.value)),
                StringKind::Utf16 => format!("L\"{}\"", c_escape(&s.value)),
                _ => format!("\"{}\"", c_escape(&s.value)),
            });
        }
        if self.an.function(v).is_some() || self.stub_name(v).is_some() {
            return self.cname(v);
        }
        if let Some(n) = self.an.display_name(v) {
            return Some(format!("&{}", self.clean(n)));
        }
        if v >= 0x1000 && self.img.section_containing(v).is_some() {
            let code = self.img.section_containing(v).is_some_and(|s| s.has_code());
            return Some(if code {
                format!("loc_{v:X}")
            } else {
                format!("&unk_{v:X}")
            });
        }
        None
    }
}

// ---------------------------------------------------------------- grafo

#[derive(Debug, Clone)]
#[allow(dead_code)] // los pc se conservan para depuración
pub(crate) enum Term {
    Ret,
    Jump(usize),
    Cond(Cond, usize, usize, Va),
    Switch(R, Vec<(u64, usize)>, Va),
    TailCall(Target, Va),
    Stop,
}

pub(crate) struct BB {
    pub start: Va,
    pub body: Vec<Lifted>,
    pub term: Term,
}

pub(crate) struct Graph {
    pub blocks: Vec<BB>,
}

pub(crate) struct Live {
    pub live_in: Vec<BTreeSet<Reg>>,
    pub live_out: Vec<BTreeSet<Reg>>,
    /// Aridad decidida por llamada (pc → n).
    pub arity: HashMap<Va, usize>,
}

impl Graph {
    fn build(cx: &Ctx, f: &Function) -> Graph {
        let mut fb: Vec<&reva_analysis::Block> = f.blocks.iter().collect();
        fb.sort_by_key(|b| b.start);
        // El bloque de entrada primero.
        if let Some(i) = fb.iter().position(|b| b.start == f.start) {
            let e = fb.remove(i);
            fb.insert(0, e);
        }
        let idx: HashMap<Va, usize> = fb.iter().enumerate().map(|(i, b)| (b.start, i)).collect();
        let mut blocks = Vec::new();
        for b in &fb {
            let mut body: Vec<Lifted> = Vec::new();
            let mut pc = b.start;
            while pc < b.end {
                let Some(w) = cx.img.read_u32(pc) else { break };
                body.push(lift::lift(pc, w));
                pc += 4;
            }
            // Separa el terminador.
            let mut term = Term::Stop;
            let last_pc = body.last().map_or(b.start, |l| l.pc);
            let last_op = body.last_mut().and_then(|l| match l.ops.last() {
                Some(I::Ret | I::Jump(_) | I::CJump(..) | I::IndJump(_)) => l.ops.pop(),
                _ => None,
            });
            let next = idx.get(&b.end).copied();
            match last_op {
                Some(I::Ret) => term = Term::Ret,
                Some(I::Jump(t)) => {
                    term = match idx.get(&t) {
                        Some(&i) => Term::Jump(i),
                        None => Term::TailCall(Target::Direct(t), last_pc),
                    }
                }
                Some(I::CJump(c, t)) => {
                    term = match (idx.get(&t), next) {
                        (Some(&ti), Some(fi)) => Term::Cond(c, ti, fi, last_pc),
                        (Some(&ti), None) => Term::Jump(ti),
                        (None, Some(fi)) => Term::Jump(fi),
                        _ => Term::Stop,
                    }
                }
                Some(I::IndJump(r)) => {
                    term = match f.jump_tables.iter().find(|j| j.branch == last_pc) {
                        Some(jt) => Term::Switch(
                            r,
                            jt.targets
                                .iter()
                                .enumerate()
                                .filter_map(|(k, t)| idx.get(t).map(|&i| (k as u64, i)))
                                .collect(),
                            last_pc,
                        ),
                        None => Term::TailCall(Target::Indirect(r), last_pc),
                    }
                }
                _ => {
                    if !matches!(
                        b.kind,
                        BlockEnd::NoReturnCall | BlockEnd::Trap | BlockEnd::Invalid
                    ) {
                        if let Some(n) = next {
                            term = Term::Jump(n);
                        }
                    }
                }
            }
            blocks.push(BB {
                start: b.start,
                body,
                term,
            });
        }
        let mut g = Graph { blocks };
        g.mark_saves();
        g
    }

    /// Stores de x19–x30 en la pila cuando su valor aún es el del llamante
    /// (prólogos, también los retrasados por shrink-wrapping).
    fn mark_saves(&mut self) {
        let n = self.blocks.len();
        // may-def hacia delante.
        let mut def_in: Vec<HashSet<Reg>> = vec![HashSet::new(); n];
        let mut def_out: Vec<HashSet<Reg>> = vec![HashSet::new(); n];
        let block_defs: Vec<HashSet<Reg>> = self
            .blocks
            .iter()
            .map(|b| {
                let mut d = HashSet::new();
                for l in &b.body {
                    for op in &l.ops {
                        if let I::Set(r, R::Load { addr, .. }, _) = op {
                            if (19..=30).contains(r) && sp_based(addr) {
                                continue; // restauración
                            }
                        }
                        if let I::Set(r, ..) = op {
                            d.insert(*r);
                        }
                    }
                }
                d
            })
            .collect();
        let mut changed = true;
        let mut guard = 0;
        while changed && guard < 100 {
            changed = false;
            guard += 1;
            for i in 0..n {
                let mut inn = HashSet::new();
                for (p, d) in def_out.iter().enumerate() {
                    if self.succs(p).contains(&i) {
                        inn.extend(d.iter().copied());
                    }
                }
                let mut out = inn.clone();
                out.extend(block_defs[i].iter().copied());
                if inn != def_in[i] || out != def_out[i] {
                    def_in[i] = inn;
                    def_out[i] = out;
                    changed = true;
                }
            }
        }
        for (i, b) in self.blocks.iter_mut().enumerate() {
            let mut defd = def_in[i].clone();
            for l in &mut b.body {
                for op in &mut l.ops {
                    if let I::Store {
                        addr,
                        val: R::Reg(r),
                        ..
                    } = op
                    {
                        if (19..=30).contains(r) && !defd.contains(r) && sp_based(addr) {
                            *op = I::Save(*r, addr.clone());
                            continue;
                        }
                    }
                    if let I::Set(r, ..) = op {
                        defd.insert(*r);
                    }
                }
            }
        }
    }

    pub fn succs(&self, i: usize) -> Vec<usize> {
        match self.blocks.get(i).map(|b| &b.term) {
            Some(Term::Jump(t)) => vec![*t],
            Some(Term::Cond(_, t, f, _)) => vec![*t, *f],
            Some(Term::Switch(_, cases, _)) => {
                let mut v: Vec<usize> = cases.iter().map(|c| c.1).collect();
                v.sort_unstable();
                v.dedup();
                v
            }
            _ => vec![],
        }
    }

    /// Aridad de cada llamada (pc → registros de argumento).
    fn arities(&self, cx: &Ctx) -> HashMap<Va, usize> {
        let mut out = HashMap::new();
        for b in &self.blocks {
            let mut written: BTreeSet<Reg> = BTreeSet::new();
            let mut ops: Vec<(Va, &I)> = b
                .body
                .iter()
                .flat_map(|l| l.ops.iter().map(move |o| (l.pc, o)))
                .collect();
            let tail = match &b.term {
                Term::TailCall(t, pc) => Some((*pc, I::Call(t.clone()))),
                _ => None,
            };
            if let Some((pc, op)) = &tail {
                ops.push((*pc, op));
            }
            for (pc, op) in ops {
                match op {
                    I::Set(r, ..) => {
                        written.insert(*r);
                    }
                    I::Call(t) => {
                        let (a, var, _, _) = cx.call_info(t, pc);
                        let heur = (0..8u8).take_while(|r| written.contains(r)).count();
                        let n = match a {
                            Some(a) if var => a.max(if cx.img.format == Format::MachO {
                                a
                            } else {
                                heur
                            }),
                            Some(a) => a,
                            None => heur,
                        };
                        out.insert(pc, n);
                        written.clear();
                        written.insert(0);
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn liveness(&self, cx: &Ctx) -> Live {
        let arity = self.arities(cx);
        let n = self.blocks.len();
        let mut uses: Vec<BTreeSet<Reg>> = vec![BTreeSet::new(); n];
        let mut defs: Vec<BTreeSet<Reg>> = vec![BTreeSet::new(); n];
        for (i, b) in self.blocks.iter().enumerate() {
            let (u, d) = (&mut uses[i], &mut defs[i]);
            let mut all: Vec<(Vec<Reg>, Vec<Reg>)> = Vec::new();
            for l in &b.body {
                for op in &l.ops {
                    let ar = if matches!(op, I::Call(_)) {
                        arity.get(&l.pc).copied().unwrap_or(0)
                    } else {
                        0
                    };
                    all.push(lift::uses_defs(op, ar, false));
                }
            }
            all.push(term_uses(&b.term, &arity));
            for (uu, dd) in all {
                for r in uu {
                    if !d.contains(&r) {
                        u.insert(r);
                    }
                }
                d.extend(dd);
            }
        }
        let mut live_in = vec![BTreeSet::new(); n];
        let mut live_out = vec![BTreeSet::new(); n];
        let mut changed = true;
        let mut guard = 0;
        while changed && guard < 200 {
            changed = false;
            guard += 1;
            for i in (0..n).rev() {
                let mut out: BTreeSet<Reg> = BTreeSet::new();
                for s in self.succs(i) {
                    if let Some(li) = live_in.get(s) {
                        out.extend(li.iter().copied());
                    }
                }
                let mut inn: BTreeSet<Reg> = uses[i].clone();
                for r in &out {
                    if !defs[i].contains(r) {
                        inn.insert(*r);
                    }
                }
                if inn != live_in[i] || out != live_out[i] {
                    changed = true;
                    live_in[i] = inn;
                    live_out[i] = out;
                }
            }
        }
        Live {
            live_in,
            live_out,
            arity,
        }
    }
}

fn sp_based(r: &R) -> bool {
    match r {
        R::Reg(31) | R::Reg(29) => true,
        R::Bin(Bin::Add | Bin::Sub, a, _) => sp_based(a),
        _ => false,
    }
}

fn term_uses(t: &Term, arity: &HashMap<Va, usize>) -> (Vec<Reg>, Vec<Reg>) {
    match t {
        Term::Ret => (vec![0], vec![]),
        Term::Cond(c, ..) => lift::uses_defs(&I::CJump(c.clone(), 0), 0, false),
        Term::Switch(r, ..) => lift::uses_defs(&I::IndJump(r.clone()), 0, false),
        Term::TailCall(tg, pc) => lift::uses_defs(
            &I::Call(tg.clone()),
            arity.get(pc).copied().unwrap_or(0),
            false,
        ),
        _ => (vec![], vec![]),
    }
}

// ---------------------------------------------------------------- ejecución simbólica

#[derive(Clone)]
struct FlagSt {
    def: FlagDef,
    /// Operandos evaluados al definir los flags.
    a: E,
    b: E,
    prev: Option<Box<FlagSt>>,
    snapshot: Vec<(Reg, u32)>,
    /// `subs/adds rd, …`: registro con el resultado (para reexpresar la condición).
    dest: Option<Reg>,
}

/// Terminador ya evaluado.
pub(crate) enum TermE {
    Ret(Option<E>),
    Jump(usize),
    Cond(E, usize, usize),
    Switch(E, Vec<(u64, usize)>),
    Tail(E, bool),
    Stop,
}

pub(crate) struct BlockOut {
    pub stmts: Vec<S>,
    pub term: TermE,
}

struct Fn<'x, 'c, 'a> {
    cx: &'x Ctx<'c, 'a>,
    params: usize,
    /// Registros con una única definición constante en toda la función (p. ej. `adrp x19`).
    const_regs: HashMap<Reg, u64>,
    explicit_defs: HashSet<Reg>,
    saved: HashMap<i64, Reg>,
    locals: BTreeSet<i64>,
    addr_taken: BTreeSet<i64>,
    vars: BTreeSet<String>,
    warnings: Vec<String>,
}

struct BState {
    regs: HashMap<Reg, E>,
    writes: HashMap<Reg, u32>,
    flags: Option<FlagSt>,
    out: Vec<S>,
    /// Stores en la zona de argumentos salientes (para variádicas de Darwin).
    outgoing: BTreeMap<i64, usize>,
    entry: bool,
}

fn cc_holds(cc: u8, nzcv: u8) -> bool {
    let (n, z, c, v) = (nzcv & 8 != 0, nzcv & 4 != 0, nzcv & 2 != 0, nzcv & 1 != 0);
    let r = match cc >> 1 {
        0 => z,
        1 => c,
        2 => n,
        3 => v,
        4 => c && !z,
        5 => n == v,
        6 => n == v && !z,
        _ => true,
    };
    if cc & 1 == 1 && cc != 15 {
        !r
    } else {
        r
    }
}

fn cmp(op: Cmp, signed: bool, bits32: bool, a: E, b: E) -> E {
    // (x + c1) op c2 → x op (c2 - c1);  (x - c1) op c2 → x op (c2 + c1)
    if let (E::Bin(o @ (Bin::Add | Bin::Sub), x, c1), E::Const(c2)) = (&a, &b) {
        if let E::Const(c1) = **c1 {
            let nc = if *o == Bin::Add {
                c2.wrapping_sub(c1)
            } else {
                c2.wrapping_add(c1)
            };
            let nc = if bits32 { u64::from(nc as u32) } else { nc };
            return E::Cmp {
                op,
                signed,
                bits32,
                a: x.clone(),
                b: Box::new(E::Const(nc)),
            };
        }
    }
    E::Cmp {
        op,
        signed,
        bits32,
        a: Box::new(a),
        b: Box::new(b),
    }
}

fn neg(e: E) -> E {
    match e {
        E::Const(c) => E::Const(c.wrapping_neg()),
        x => E::Neg(Box::new(x)),
    }
}

impl<'x, 'c, 'a> Fn<'x, 'c, 'a> {
    fn name(&self, r: Reg) -> String {
        if r >= V0 {
            return format!("q{}", r - V0);
        }
        if (r as usize) < 8 && (r as usize) < self.params && !self.explicit_defs.contains(&r) {
            return format!("a{}", r + 1);
        }
        format!("v{r}")
    }

    fn read(&self, st: &BState, r: Reg) -> E {
        if let Some(e) = st.regs.get(&r) {
            return e.clone();
        }
        if st.entry {
            if (r as usize) < 8 && (r as usize) < self.params {
                return E::var(format!("a{}", r + 1));
            }
            if (19..=30).contains(&r) {
                return E::Entry(r);
            }
        }
        if r == SP {
            return E::Sp(0);
        }
        if let Some(c) = self.const_regs.get(&r) {
            return E::Const(*c);
        }
        E::var(self.name(r))
    }

    fn eval(&mut self, st: &BState, r: &R) -> E {
        match r {
            R::Reg(x) => self.read(st, *x),
            R::Const(c) => E::Const(*c),
            R::Load { addr, size, signed } => {
                let a = self.eval(st, addr);
                self.load(a, *size, *signed)
            }
            R::Bin(op, a, b) => {
                let (a, b) = (self.eval(st, a), self.eval(st, b));
                E::bin(*op, a, b)
            }
            R::Neg(a) => neg(self.eval(st, a)),
            R::Not(a) => match self.eval(st, a) {
                E::Const(c) => E::Const(!c),
                x => E::Not(Box::new(x)),
            },
            R::Ext { bits, signed, e } => {
                let x = self.eval(st, e);
                match x {
                    E::Const(c) => {
                        let m = if *bits >= 64 {
                            u64::MAX
                        } else {
                            (1u64 << bits) - 1
                        };
                        let v = c & m;
                        E::Const(if *signed && *bits < 64 && v >> (bits - 1) & 1 == 1 {
                            v | !m
                        } else {
                            v
                        })
                    }
                    E::Load {
                        size, signed: s2, ..
                    } if size <= *bits && (s2 == *signed || size < *bits) => x,
                    E::Cmp { .. } => x,
                    x => E::Cast {
                        bits: *bits,
                        signed: *signed,
                        e: Box::new(x),
                    },
                }
            }
            R::Ite(cc, a, b) => {
                let c = self.cond(st, *cc, false);
                let (a, b) = (self.eval(st, a), self.eval(st, b));
                match (&a, &b) {
                    (E::Const(1), E::Const(0)) => c,
                    (E::Const(0), E::Const(1)) => c.lnot(),
                    _ => E::Ite(Box::new(c), Box::new(a), Box::new(b)),
                }
            }
            R::Cond(cc) => self.cond(st, *cc, false),
            R::Unknown(t) => E::Unknown(t.clone()),
        }
    }

    fn load(&mut self, a: E, size: u8, signed: bool) -> E {
        if let E::Const(c) = a {
            // Punteros constantes en secciones de solo lectura (GOT, selrefs…).
            if let Some(s) = self.cx.img.section_containing(c) {
                let ro = matches!(
                    s.sectname.as_str(),
                    "__got"
                        | "__auth_got"
                        | "__const"
                        | "__objc_selrefs"
                        | "__objc_classrefs"
                        | "__objc_superrefs"
                        | ".got"
                        | ".data.rel.ro"
                        | ".rdata"
                        | "__auth_ptr"
                        | "__la_symbol_ptr"
                ) || s.segname == "__DATA_CONST";
                if ro && size == 64 {
                    if s.sectname == "__objc_selrefs" {
                        if let Some(t) = self.cx.img.ptr(c).addr() {
                            if let Some(sel) = self.cx.img.cstring(t, 256) {
                                return E::Raw(format!("@selector({sel})"));
                            }
                        }
                    }
                    if s.sectname == "__objc_classrefs" || s.sectname == "__objc_superrefs" {
                        if let Some(n) = self.cx.an.name(c) {
                            let n = n
                                .trim_start_matches("classRef_")
                                .trim_start_matches("superRef_");
                            return E::Raw(n.to_string());
                        }
                    }
                    match self.cx.img.ptr(c) {
                        Ptr::Import { name, .. } => {
                            return E::Raw(format!("&{}", self.cx.clean(&name)))
                        }
                        Ptr::Addr { va, .. } if va != 0 => return E::Const(va),
                        _ => {}
                    }
                }
            }
        }
        E::Load {
            addr: Box::new(a),
            size,
            signed,
        }
    }

    fn flag_operands(&mut self, st: &BState, f: &FlagDef) -> (E, E) {
        match f {
            FlagDef::Sub { a, b, .. }
            | FlagDef::Add { a, b, .. }
            | FlagDef::And { a, b, .. }
            | FlagDef::Ccmp { a, b, .. } => (self.eval(st, a), self.eval(st, b)),
            FlagDef::Unknown => (E::Unknown("flags".into()), E::Const(0)),
        }
    }

    fn cond_of(&self, f: &FlagSt, cc: u8, a: E, b: E) -> E {
        let w32 = match &f.def {
            FlagDef::Sub { w32, .. }
            | FlagDef::Add { w32, .. }
            | FlagDef::And { w32, .. }
            | FlagDef::Ccmp { w32, .. } => *w32,
            FlagDef::Unknown => false,
        };
        let base = |cc: u8, a: E, b: E, is_and: bool| -> E {
            if is_and {
                let x = E::bin(Bin::And, a, b);
                return match cc {
                    0 => cmp(Cmp::Eq, false, w32, x, E::Const(0)),
                    1 => cmp(Cmp::Ne, false, w32, x, E::Const(0)),
                    4 | 11 => cmp(Cmp::Lt, true, w32, x, E::Const(0)),
                    5 | 10 => cmp(Cmp::Ge, true, w32, x, E::Const(0)),
                    12 => cmp(Cmp::Gt, true, w32, x, E::Const(0)),
                    13 => cmp(Cmp::Le, true, w32, x, E::Const(0)),
                    14 | 15 => E::Const(1),
                    _ => E::Raw(format!("__flags_{cc}({})", render(&x, &expr::NoNames))),
                };
            }
            match cc {
                0 => cmp(Cmp::Eq, false, w32, a, b),
                1 => cmp(Cmp::Ne, false, w32, a, b),
                2 => cmp(Cmp::Ge, false, w32, a, b),
                3 => cmp(Cmp::Lt, false, w32, a, b),
                4 => cmp(Cmp::Lt, true, w32, E::bin(Bin::Sub, a, b), E::Const(0)),
                5 => cmp(Cmp::Ge, true, w32, E::bin(Bin::Sub, a, b), E::Const(0)),
                6 => E::Raw(format!(
                    "__OFSUB__({}, {})",
                    render(&a, &expr::NoNames),
                    render(&b, &expr::NoNames)
                )),
                7 => E::Raw(format!(
                    "!__OFSUB__({}, {})",
                    render(&a, &expr::NoNames),
                    render(&b, &expr::NoNames)
                )),
                8 => cmp(Cmp::Gt, false, w32, a, b),
                9 => cmp(Cmp::Le, false, w32, a, b),
                10 => cmp(Cmp::Ge, true, w32, a, b),
                11 => cmp(Cmp::Lt, true, w32, a, b),
                12 => cmp(Cmp::Gt, true, w32, a, b),
                13 => cmp(Cmp::Le, true, w32, a, b),
                _ => E::Const(1),
            }
        };
        match &f.def {
            FlagDef::Sub { .. } => base(cc, a, b, false),
            FlagDef::Add { .. } => base(cc, a, neg(b), false),
            FlagDef::And { .. } => base(cc, a, b, true),
            FlagDef::Ccmp {
                cc: pcc, nzcv, add, ..
            } => {
                let x = base(cc, a, if *add { neg(b) } else { b }, false);
                let prev = match &f.prev {
                    Some(p) => self.cond_of(p, *pcc, p.a.clone(), p.b.clone()),
                    None => E::Raw("__flags".into()),
                };
                if cc_holds(cc, *nzcv) {
                    E::Bin(Bin::LOr, Box::new(prev.lnot()), Box::new(x))
                } else {
                    E::Bin(Bin::LAnd, Box::new(prev), Box::new(x))
                }
            }
            FlagDef::Unknown => E::Raw(format!("__flags_{cc}")),
        }
    }

    /// Condición sobre los flags vigentes; `lazy` = reevaluar los operandos
    /// con el estado actual si sus registros no han cambiado desde el `cmp`.
    fn cond(&mut self, st: &BState, cc: u8, lazy: bool) -> E {
        let Some(f) = st.flags.clone() else {
            return E::Raw(format!("__flags_{cc}"));
        };
        let unchanged = f
            .snapshot
            .iter()
            .all(|(r, n)| st.writes.get(r).copied().unwrap_or(0) == *n);
        // `subs x8, x8, #1; b.ne/b.gt…` → condición sobre el resultado (`x8 != 0`).
        if let (true, Some(rd), FlagDef::Sub { w32, .. } | FlagDef::Add { w32, .. }) =
            (lazy, f.dest, &f.def)
        {
            if matches!(cc, 0 | 1 | 4 | 5 | 10..=13)
                && st.writes.get(&rd).copied().unwrap_or(0)
                    == f.snapshot.iter().find(|x| x.0 == rd).map_or(1, |x| x.1 + 1)
            {
                let res = self.read(st, rd);
                let (op, signed) = match cc {
                    0 => (Cmp::Eq, false),
                    1 => (Cmp::Ne, false),
                    4 | 11 => (Cmp::Lt, true),
                    5 | 10 => (Cmp::Ge, true),
                    12 => (Cmp::Gt, true),
                    _ => (Cmp::Le, true),
                };
                // Sin simplificar: así `x8 - 1` se reconoce luego como la variable asignada.
                return E::Cmp {
                    op,
                    signed,
                    bits32: *w32,
                    a: Box::new(res),
                    b: Box::new(E::Const(0)),
                };
            }
        }
        let (a, b) = if lazy && unchanged && !matches!(f.def, FlagDef::Ccmp { .. }) {
            self.flag_operands(st, &f.def)
        } else if let (true, Some(rd)) = (lazy, f.dest) {
            // `subs x8, x8, #1; b.ne` → el valor antiguo es `x8 + 1` (o `x8 - b` en adds).
            let only_subs = f
                .snapshot
                .iter()
                .all(|(r, n)| st.writes.get(r).copied().unwrap_or(0) == *n + u32::from(*r == rd));
            if only_subs && f.b.as_const().is_some() {
                let now = self.read(st, rd);
                let old = match f.def {
                    FlagDef::Sub { .. } => E::bin(Bin::Add, now, f.b.clone()),
                    _ => E::bin(Bin::Sub, now, f.b.clone()),
                };
                (old, f.b.clone())
            } else {
                (f.a.clone(), f.b.clone())
            }
        } else {
            (f.a.clone(), f.b.clone())
        };
        self.cond_of(&f, cc, a, b)
    }

    fn eval_cond(&mut self, st: &BState, c: &Cond) -> E {
        match c {
            Cond::Flags(cc) => self.cond(st, *cc, true),
            Cond::Zero { r, nz, w32 } => {
                let x = self.eval(st, r);
                match x {
                    E::Cmp { .. } => {
                        if *nz {
                            x
                        } else {
                            x.lnot()
                        }
                    }
                    x => E::Cmp {
                        op: if *nz { Cmp::Ne } else { Cmp::Eq },
                        signed: false,
                        bits32: *w32,
                        a: Box::new(x),
                        b: Box::new(E::Const(0)),
                    },
                }
            }
            Cond::Bit { r, bit, nz } => {
                let x = self.eval(st, r);
                if let E::Cmp { .. } = x {
                    if *bit == 0 {
                        return if *nz { x } else { x.lnot() };
                    }
                }
                let t = E::bin(Bin::And, x, E::Const(1u64 << (bit & 63)));
                cmp(
                    if *nz { Cmp::Ne } else { Cmp::Eq },
                    false,
                    false,
                    t,
                    E::Const(0),
                )
            }
        }
    }

    fn emit_assign(&mut self, st: &mut BState, r: Reg, e: E, pc: Va) {
        let name = self.name(r);
        // Otras expresiones que leen la variable antigua: materializarlas antes.
        let dependents: Vec<Reg> = st
            .regs
            .iter()
            .filter(|(k, v)| **k != r && v.mentions(&name) && **k != SP && **k != 29)
            .map(|(k, _)| *k)
            .collect();
        for d in dependents {
            if let Some(v) = st.regs.get(&d).cloned() {
                let dn = self.name(d);
                if dn == name {
                    continue;
                }
                self.vars.insert(dn.clone());
                st.out.push(S::Assign(E::var(dn.clone()), v, Some(pc)));
                st.regs.insert(d, E::var(dn));
            }
        }
        self.vars.insert(name.clone());
        st.out.push(S::Assign(E::var(name.clone()), e, Some(pc)));
        st.regs.insert(r, E::var(name));
    }

    /// Materializa registros vivos que dependen de memoria (antes de un store/llamada).
    fn flush_mem(&mut self, st: &mut BState, live: &BTreeSet<Reg>, pc: Va) {
        let regs: Vec<Reg> = st
            .regs
            .iter()
            .filter(|(r, e)| live.contains(r) && **r != SP && **r != 29 && e.has_effect_dep())
            .map(|(r, _)| *r)
            .collect();
        for r in regs {
            if let Some(e) = st.regs.get(&r).cloned() {
                if e != E::var(self.name(r)) {
                    self.emit_assign(st, r, e, pc);
                }
            }
        }
    }

    fn run_block(
        &mut self,
        g: &Graph,
        live: &Live,
        bi: usize,
        entry_sp: i64,
        entry_fp: Option<i64>,
        flags_in: Option<FlagSt>,
    ) -> (BlockOut, Option<FlagSt>) {
        let b = &g.blocks[bi];
        let mut st = BState {
            regs: HashMap::new(),
            writes: HashMap::new(),
            flags: None,
            out: Vec::new(),
            outgoing: BTreeMap::new(),
            entry: bi == 0,
        };
        st.regs.insert(SP, E::Sp(entry_sp));
        if let Some(fp) = entry_fp {
            st.regs.insert(29, E::Sp(fp));
        }
        // Liveness por operación (hacia atrás).
        let ops: Vec<(Va, &I)> = b
            .body
            .iter()
            .flat_map(|l| l.ops.iter().map(move |o| (l.pc, o)))
            .collect();
        let mut after: Vec<BTreeSet<Reg>> = vec![BTreeSet::new(); ops.len()];
        let mut cur: BTreeSet<Reg> = live.live_out[bi].clone();
        let (tu, _) = term_uses(&b.term, &live.arity);
        cur.extend(tu.iter().copied());
        for (k, (pc, op)) in ops.iter().enumerate().rev() {
            after[k] = cur.clone();
            let ar = live.arity.get(pc).copied().unwrap_or(0);
            let (u, d) = lift::uses_defs(op, ar, false);
            for r in d {
                cur.remove(&r);
            }
            cur.extend(u);
        }

        // Usos posteriores de cada definición (para no duplicar expresiones).
        let (tuses, _) = term_uses(&b.term, &live.arity);
        let mut use_count: Vec<usize> = vec![0; ops.len()];
        for (k, (_, op)) in ops.iter().enumerate() {
            let I::Set(r, ..) = op else { continue };
            let mut n = 0usize;
            let mut redefined = false;
            for (pc2, op2) in ops.iter().skip(k + 1) {
                let ar = live.arity.get(pc2).copied().unwrap_or(0);
                let (u, d) = lift::uses_defs(op2, ar, false);
                n += u.iter().filter(|x| *x == r).count();
                if d.contains(r) {
                    redefined = true;
                    break;
                }
            }
            if !redefined {
                n += tuses.iter().filter(|x| *x == r).count();
                if live.live_out[bi].contains(r) {
                    n += 1;
                }
            }
            use_count[k] = n;
        }
        st.flags = flags_in;
        let live_in = &live.live_in[bi];

        for (k, (pc, op)) in ops.iter().enumerate() {
            let pc = *pc;
            let la = &after[k];
            match op {
                I::Set(r, e, _) => {
                    let v = self.eval(&st, e);
                    let r = *r;
                    if r == 30 {
                        continue;
                    }
                    // Restauración de un registro preservado.
                    if let E::Load { addr, .. } = &v {
                        if let E::Sp(o) = **addr {
                            if self.saved.get(&o) == Some(&r) {
                                st.regs.remove(&r);
                                continue;
                            }
                        }
                    }
                    *st.writes.entry(r).or_default() += 1;
                    if r == SP || r == 29 {
                        st.regs.insert(r, v);
                        continue;
                    }
                    let multi = use_count[k] >= 2 && !trivial(&v);
                    if la.contains(&r) && (multi || v.depth() > 9 || matches!(v, E::Unknown(_))) {
                        self.emit_assign(&mut st, r, v, pc);
                    } else {
                        st.regs.insert(r, v);
                    }
                }
                I::Store { addr, size, val } => {
                    let a = self.eval(&st, addr);
                    let v = self.eval(&st, val);
                    if let (E::Sp(o), E::Entry(r)) = (&a, &v) {
                        self.saved.insert(*o, *r);
                        continue;
                    }
                    // Prólogo retrasado (shrink-wrapping): guarda de un registro preservado
                    // cuyo valor aún es el del llamante.
                    if let (E::Sp(o), R::Reg(r)) = (&a, val) {
                        if (19..=30).contains(r)
                            && !live_in.contains(r)
                            && st.writes.get(r).copied().unwrap_or(0) == 0
                        {
                            self.saved.insert(*o, *r);
                            continue;
                        }
                    }
                    self.flush_mem(&mut st, la, pc);
                    let cur_sp = match st.regs.get(&SP) {
                        Some(E::Sp(s)) => Some(*s),
                        _ => None,
                    };
                    if let (E::Sp(o), Some(s)) = (&a, cur_sp) {
                        if *o >= s && *o < s + 64 {
                            st.outgoing.insert(*o - s, st.out.len());
                        }
                    }
                    st.out.push(S::Assign(
                        E::Load {
                            addr: Box::new(a),
                            size: *size,
                            signed: false,
                        },
                        v,
                        Some(pc),
                    ));
                }
                I::Flags(f) => {
                    let (a, b2) = self.flag_operands(&st, f);
                    let mut regs = Vec::new();
                    if let FlagDef::Sub { a, b, .. }
                    | FlagDef::Add { a, b, .. }
                    | FlagDef::And { a, b, .. } = f
                    {
                        a.regs(&mut regs);
                        b.regs(&mut regs);
                    }
                    let snapshot = regs
                        .iter()
                        .map(|r| (*r, st.writes.get(r).copied().unwrap_or(0)))
                        .collect();
                    let prev = if matches!(f, FlagDef::Ccmp { .. }) {
                        st.flags.take().map(Box::new)
                    } else {
                        None
                    };
                    let dest = match ops.get(k + 1) {
                        Some((p2, I::Set(rd, R::Bin(Bin::Sub | Bin::Add, _, _), _)))
                            if *p2 == pc
                                && matches!(f, FlagDef::Sub { .. } | FlagDef::Add { .. }) =>
                        {
                            Some(*rd)
                        }
                        _ => None,
                    };
                    st.flags = Some(FlagSt {
                        def: f.clone(),
                        a,
                        b: b2,
                        prev,
                        snapshot,
                        dest,
                    });
                }
                I::Call(t) => {
                    let ar = live.arity.get(&pc).copied().unwrap_or(0);
                    let (_, variadic, void, name) = self.cx.call_info(t, pc);
                    let mut args: Vec<E> = (0..ar).map(|r| self.read(&st, r as Reg)).collect();
                    let callee = match t {
                        Target::Direct(va) => match &name {
                            Some(n) => E::Raw(n.clone()),
                            None => E::Raw(format!("sub_{va:X}")),
                        },
                        Target::Indirect(r) => match &name {
                            Some(n) => E::Raw(n.clone()),
                            None => self.eval(&st, r),
                        },
                    };
                    // Variádicas: cuenta los especificadores de formato.
                    if variadic {
                        let fmt_idx = ar.saturating_sub(1);
                        let extra = args
                            .get(fmt_idx)
                            .and_then(|f| f.as_const())
                            .and_then(|c| self.cx.an.string_at(c))
                            .map(|s| count_format_args(&s.value))
                            .unwrap_or(0);
                        if self.cx.img.format == Format::MachO {
                            let cur_sp = match st.regs.get(&SP) {
                                Some(E::Sp(s)) => *s,
                                _ => 0,
                            };
                            let mut drop: Vec<usize> = Vec::new();
                            for j in 0..extra {
                                let off = (j * 8) as i64;
                                if let Some(&ix) = st.outgoing.get(&off) {
                                    if let Some(S::Assign(_, v, _)) = st.out.get(ix) {
                                        args.push(v.clone());
                                        drop.push(ix);
                                    }
                                } else {
                                    args.push(E::Load {
                                        addr: Box::new(E::Sp(cur_sp + off)),
                                        size: 64,
                                        signed: false,
                                    });
                                }
                            }
                            drop.sort_unstable();
                            for ix in drop.into_iter().rev() {
                                if let Some(s) = st.out.get_mut(ix) {
                                    *s = S::Nop;
                                }
                            }
                        } else {
                            for j in 0..extra {
                                let r = (ar + j).min(7) as Reg;
                                args.push(self.read(&st, r));
                            }
                        }
                    }
                    st.outgoing.clear();
                    let callexpr = if name
                        .as_deref()
                        .is_some_and(|n| n.contains("objc_msgSend") && !n.contains("Super"))
                    {
                        self.msgsend(&st, pc)
                    } else {
                        E::Call(Box::new(callee), args)
                    };
                    self.flush_mem(&mut st, la, pc);
                    for r in (0..=18).chain(V0..V0 + 32) {
                        st.regs.remove(&r);
                    }
                    *st.writes.entry(0).or_default() += 1;
                    if la.contains(&0) && !void {
                        self.emit_assign(&mut st, 0, callexpr, pc);
                    } else {
                        st.out.push(S::Expr(callexpr, Some(pc)));
                    }
                    st.flags = None;
                }
                I::Svc(n) => {
                    let args: Vec<E> = [16u8, 0, 1, 2].iter().map(|r| self.read(&st, *r)).collect();
                    let e = E::Call(
                        Box::new(E::Raw(if *n == 0x80 {
                            "__syscall".into()
                        } else {
                            format!("__svc_{n:#x}")
                        })),
                        args,
                    );
                    if la.contains(&0) {
                        self.emit_assign(&mut st, 0, e, pc);
                    } else {
                        st.out.push(S::Expr(e, Some(pc)));
                    }
                }
                I::Asm(t, defs) => match defs.as_slice() {
                    [d] if *d < 31 && la.contains(d) => {
                        self.emit_assign(&mut st, *d, E::Unknown(t.clone()), pc)
                    }
                    [d] => {
                        st.regs.remove(d);
                        st.out.push(S::Asm(t.clone(), Some(pc)));
                    }
                    _ => st.out.push(S::Asm(t.clone(), Some(pc))),
                },
                I::Save(r, addr) => {
                    if let E::Sp(o) = self.eval(&st, addr) {
                        self.saved.insert(o, *r);
                    }
                }
                I::Ret | I::Jump(_) | I::CJump(..) | I::IndJump(_) => {}
            }
        }

        // ---- fin de bloque: variables vivas a la salida.
        let term_pc = b.body.last().map(|l| l.pc);
        let lo = &live.live_out[bi];
        let mut pending: Vec<(Reg, E)> = Vec::new();
        for &r in lo {
            if r < 31 && r != 29 && !st.regs.contains_key(&r) && !self.const_regs.contains_key(&r) {
                let e = self.read(&st, r);
                if e != E::var(self.name(r)) && !matches!(e, E::Entry(_)) {
                    pending.push((r, e));
                }
            }
        }
        for (&r, e) in &st.regs {
            if r == SP || r == 29 || r == 30 || r == FLAGS || matches!(e, E::Entry(_)) {
                continue;
            }
            if lo.contains(&r)
                && *e != E::var(self.name(r))
                && !(self.const_regs.contains_key(&r) && matches!(e, E::Const(_)))
            {
                pending.push((r, e.clone()));
            }
        }
        let term = match &b.term {
            Term::Ret => TermE::Ret(Some(self.read(&st, 0))),
            Term::Jump(t) => TermE::Jump(*t),
            Term::Stop => TermE::Stop,
            Term::Cond(c, t, f, _) => TermE::Cond(self.eval_cond(&st, c), *t, *f),
            Term::Switch(r, cases, _) => {
                let mut tgt = self.eval(&st, r);
                let mut used: Vec<(usize, String)> = Vec::new();
                for (ix, s2) in st.out.iter().enumerate().rev() {
                    if let S::Assign(E::Var(n), e, _) = s2 {
                        if tgt.mentions(n) {
                            tgt = subst(&tgt, n, e);
                            used.push((ix, n.clone()));
                        }
                    }
                }
                for (ix, n) in used {
                    let live_reg =
                        (0..31u8).any(|r| live.live_out[bi].contains(&r) && self.name(r) == n);
                    let later = st.out.iter().skip(ix + 1).any(|s2| match s2 {
                        S::Assign(l, r2, _) => {
                            (!matches!(l, E::Var(x) if *x == n) && l.mentions(&n))
                                || r2.mentions(&n)
                        }
                        S::Expr(e, _) => e.mentions(&n),
                        _ => false,
                    });
                    if !live_reg && !later {
                        if let Some(x) = st.out.get_mut(ix) {
                            *x = S::Nop;
                        }
                    }
                }
                TermE::Switch(switch_index(&tgt), cases.clone())
            }
            Term::TailCall(t, pc) => {
                let ar = live.arity.get(pc).copied().unwrap_or(0);
                let (_, _, void, name) = self.cx.call_info(t, *pc);
                let args: Vec<E> = (0..ar).map(|r| self.read(&st, r as Reg)).collect();
                let callee = match (t, name) {
                    (_, Some(n)) => E::Raw(n),
                    (Target::Direct(va), None) => E::Raw(format!("sub_{va:X}")),
                    (Target::Indirect(r), None) => self.eval(&st, r),
                };
                TermE::Tail(E::Call(Box::new(callee), args), void)
            }
        };
        // El terminador se evaluó con los valores previos a las asignaciones
        // finales: reexprésalo con las variables nuevas (o temporales si hace falta).
        let pnames: Vec<(String, E)> = pending
            .iter()
            .map(|(r, e)| (self.name(*r), e.clone()))
            .collect();
        let marked: Vec<(String, E)> = pnames
            .iter()
            .map(|(n, v)| (format!("\u{1}{n}"), v.clone()))
            .collect();
        let fix = |e: E, this: &mut Self, st: &mut BState| -> E {
            // Las variables nuevas se marcan para no confundirlas con los valores antiguos.
            let mut e = replace_by_vars(&e, &marked);
            for (n, pv) in &pnames {
                if e.mentions(n) {
                    // v = v ± c  →  el valor anterior es v ∓ c (sin temporal).
                    if let E::Bin(op @ (Bin::Add | Bin::Sub), x, c) = pv {
                        if matches!(&**x, E::Var(m) if m == n) && matches!(**c, E::Const(_)) {
                            let inv = if *op == Bin::Add { Bin::Sub } else { Bin::Add };
                            e = subst(&e, n, &E::bin(inv, E::var(n.clone()), (**c).clone()));
                            continue;
                        }
                    }
                    let tmp = format!("t{}", n.trim_start_matches('v'));
                    this.vars.insert(tmp.clone());
                    st.out
                        .push(S::Assign(E::var(tmp.clone()), E::var(n.clone()), term_pc));
                    e = subst(&e, n, &E::var(tmp));
                }
            }
            for (n, _) in &pnames {
                e = subst(&e, &format!("\u{1}{n}"), &E::var(n.clone()));
            }
            e
        };
        let term = match term {
            TermE::Cond(c, t, f) => TermE::Cond(norm_cmp(fix(c, self, &mut st)), t, f),
            TermE::Switch(e, cs) => TermE::Switch(fix(e, self, &mut st), cs),
            x => x,
        };
        pending.sort_by_key(|p| p.0);
        // Asignación paralela: primero las que nadie más lee.
        let mut guard = 0;
        while !pending.is_empty() && guard < 64 {
            guard += 1;
            let pos = pending.iter().position(|(r, _)| {
                let n = self.name(*r);
                !pending.iter().any(|(r2, e2)| r2 != r && e2.mentions(&n))
            });
            match pos {
                Some(i) => {
                    let (r, e) = pending.remove(i);
                    let n = self.name(r);
                    self.vars.insert(n.clone());
                    st.out.push(S::Assign(E::var(n.clone()), e, term_pc));
                    st.regs.insert(r, E::var(n));
                }
                None => {
                    // Ciclo (swap): temporal.
                    let (r, e) = pending.remove(0);
                    let n = self.name(r);
                    let tmp = format!("t{r}");
                    self.vars.insert(tmp.clone());
                    st.out
                        .push(S::Assign(E::var(tmp.clone()), E::var(n.clone()), term_pc));
                    for p in &mut pending {
                        p.1 = subst(&p.1, &n, &E::var(tmp.clone()));
                    }
                    self.vars.insert(n.clone());
                    st.out.push(S::Assign(E::var(n.clone()), e, term_pc));
                    st.regs.insert(r, E::var(n));
                }
            }
        }

        // Flags vivos hacia los sucesores.
        let flags_out = if live.live_out[bi].contains(&FLAGS) {
            st.flags.clone().map(|mut f| {
                let unchanged = f
                    .snapshot
                    .iter()
                    .all(|(r, n)| st.writes.get(r).copied().unwrap_or(0) == *n);
                if unchanged && !matches!(f.def, FlagDef::Ccmp { .. }) {
                    let (a, b2) = self.flag_operands(&st, &f.def);
                    f.a = a;
                    f.b = b2;
                }
                f.snapshot = vec![(255, u32::MAX)];
                f.dest = None;
                f
            })
        } else {
            None
        };
        let stmts = st
            .out
            .into_iter()
            .filter(|s| !matches!(s, S::Nop))
            .collect();
        (BlockOut { stmts, term }, flags_out)
    }

    fn msgsend(&mut self, st: &BState, pc: Va) -> E {
        let recv = self.read(st, 0);
        let sel_e = self.read(st, 1);
        let sel = self
            .cx
            .an
            .msgsend_at(pc)
            .map(|m| m.selector.clone())
            .or_else(|| match &sel_e {
                E::Raw(s) => s
                    .strip_prefix("@selector(")
                    .and_then(|x| x.strip_suffix(')'))
                    .map(str::to_string),
                _ => None,
            });
        match sel {
            Some(sel) => {
                let n = sel.matches(':').count().min(6);
                let args = (0..n).map(|i| self.read(st, (2 + i) as Reg)).collect();
                E::Msg {
                    recv: Box::new(recv),
                    sel,
                    args,
                }
            }
            None => E::Call(Box::new(E::Raw("objc_msgSend".into())), vec![recv, sel_e]),
        }
    }
}

/// Aplica la simplificación de comparaciones `(x ± c1) op c2` en todo el árbol.
fn norm_cmp(e: E) -> E {
    match e {
        E::Cmp {
            op,
            signed,
            bits32,
            a,
            b,
        } => cmp(op, signed, bits32, norm_cmp(*a), norm_cmp(*b)),
        E::Bin(op, a, b) => E::Bin(op, Box::new(norm_cmp(*a)), Box::new(norm_cmp(*b))),
        E::LNot(x) => E::LNot(Box::new(norm_cmp(*x))),
        x => x,
    }
}

/// Sustituye subexpresiones iguales a un valor asignado por su variable.
fn replace_by_vars(e: &E, p: &[(String, E)]) -> E {
    for (n, v) in p {
        if e == v && !matches!(v, E::Var(_) | E::Const(_)) {
            return E::var(n.clone());
        }
    }
    match e {
        E::Load { addr, size, signed } => E::Load {
            addr: Box::new(replace_by_vars(addr, p)),
            size: *size,
            signed: *signed,
        },
        E::Bin(op, a, b) => E::Bin(
            *op,
            Box::new(replace_by_vars(a, p)),
            Box::new(replace_by_vars(b, p)),
        ),
        E::Cmp {
            op,
            signed,
            bits32,
            a,
            b,
        } => E::Cmp {
            op: *op,
            signed: *signed,
            bits32: *bits32,
            a: Box::new(replace_by_vars(a, p)),
            b: Box::new(replace_by_vars(b, p)),
        },
        E::Neg(x) => E::Neg(Box::new(replace_by_vars(x, p))),
        E::Not(x) => E::Not(Box::new(replace_by_vars(x, p))),
        E::LNot(x) => E::LNot(Box::new(replace_by_vars(x, p))),
        E::Cast { bits, signed, e } => E::Cast {
            bits: *bits,
            signed: *signed,
            e: Box::new(replace_by_vars(e, p)),
        },
        E::Ite(a, b, c) => E::Ite(
            Box::new(replace_by_vars(a, p)),
            Box::new(replace_by_vars(b, p)),
            Box::new(replace_by_vars(c, p)),
        ),
        x => x.clone(),
    }
}

/// Expresión barata de repetir (no merece variable propia).
fn trivial(e: &E) -> bool {
    match e {
        E::Var(_) | E::Const(_) | E::Sp(_) | E::Raw(_) | E::Entry(_) => true,
        E::Bin(Bin::Add | Bin::Sub, a, b) => {
            matches!(**a, E::Var(_) | E::Sp(_)) && matches!(**b, E::Const(_))
        }
        E::Cast { e, .. } => matches!(**e, E::Var(_)),
        E::Load { addr, .. } => matches!(**addr, E::Sp(_) | E::Const(_)),
        _ => false,
    }
}

fn subst(e: &E, name: &str, by: &E) -> E {
    match e {
        E::Var(n) if n == name => by.clone(),
        E::Load { addr, size, signed } => E::Load {
            addr: Box::new(subst(addr, name, by)),
            size: *size,
            signed: *signed,
        },
        E::Bin(op, a, b) => E::Bin(
            *op,
            Box::new(subst(a, name, by)),
            Box::new(subst(b, name, by)),
        ),
        E::Cmp {
            op,
            signed,
            bits32,
            a,
            b,
        } => E::Cmp {
            op: *op,
            signed: *signed,
            bits32: *bits32,
            a: Box::new(subst(a, name, by)),
            b: Box::new(subst(b, name, by)),
        },
        E::Neg(x) => E::Neg(Box::new(subst(x, name, by))),
        E::Not(x) => E::Not(Box::new(subst(x, name, by))),
        E::LNot(x) => E::LNot(Box::new(subst(x, name, by))),
        E::Cast { bits, signed, e } => E::Cast {
            bits: *bits,
            signed: *signed,
            e: Box::new(subst(e, name, by)),
        },
        E::Ite(a, b, c) => E::Ite(
            Box::new(subst(a, name, by)),
            Box::new(subst(b, name, by)),
            Box::new(subst(c, name, by)),
        ),
        E::Call(f, a) => E::Call(f.clone(), a.iter().map(|x| subst(x, name, by)).collect()),
        E::Msg { recv, sel, args } => E::Msg {
            recv: Box::new(subst(recv, name, by)),
            sel: sel.clone(),
            args: args.iter().map(|x| subst(x, name, by)).collect(),
        },
        x => x.clone(),
    }
}

/// `table + *(int*)(table + (idx << 2))` → `idx`.
fn switch_index(t: &E) -> E {
    fn find(e: &E) -> Option<E> {
        match e {
            E::Load { addr, .. } => match &**addr {
                E::Bin(Bin::Add, _, b) => match &**b {
                    E::Bin(Bin::Shl, i, _) => Some((**i).clone()),
                    E::Cast { .. } | E::Var(_) => Some((**b).clone()),
                    _ => None,
                },
                _ => None,
            },
            E::Bin(_, a, b) => find(a).or_else(|| find(b)),
            E::Cast { e, .. } => find(e),
            _ => None,
        }
    }
    let i = find(t).unwrap_or_else(|| t.clone());
    match i {
        E::Cast { e, bits: 32, .. } => *e,
        x => x,
    }
}

/// Desplazamiento de `sp` (y `x29`) a la entrada de cada bloque.
fn stack_offsets(g: &Graph) -> (Vec<i64>, Vec<Option<i64>>) {
    let n = g.blocks.len();
    let mut sp: Vec<Option<i64>> = vec![None; n];
    let mut fp: Vec<Option<i64>> = vec![None; n];
    if n == 0 {
        return (vec![], vec![]);
    }
    sp[0] = Some(0);
    let mut work = vec![0usize];
    let mut seen = HashSet::new();
    while let Some(i) = work.pop() {
        if !seen.insert(i) {
            continue;
        }
        let (mut s, mut f) = (sp[i].unwrap_or(0), fp[i]);
        let ev = |r: &R, s: i64, f: Option<i64>| -> Option<i64> {
            fn go(r: &R, s: i64, f: Option<i64>) -> Option<i64> {
                match r {
                    R::Reg(31) => Some(s),
                    R::Reg(29) => f,
                    R::Bin(Bin::Add, a, b) => match &**b {
                        R::Const(c) => go(a, s, f).map(|x| x.wrapping_add(*c as i64)),
                        _ => None,
                    },
                    R::Bin(Bin::Sub, a, b) => match &**b {
                        R::Const(c) => go(a, s, f).map(|x| x.wrapping_sub(*c as i64)),
                        _ => None,
                    },
                    _ => None,
                }
            }
            go(r, s, f)
        };
        for l in &g.blocks[i].body {
            for op in &l.ops {
                if let I::Set(r, e, _) = op {
                    if *r == SP {
                        if let Some(v) = ev(e, s, f) {
                            s = v;
                        }
                    } else if *r == 29 {
                        f = ev(e, s, f);
                    }
                }
            }
        }
        for su in g.succs(i) {
            if sp.get(su).is_some_and(Option::is_none) {
                sp[su] = Some(s);
                fp[su] = f;
            }
            work.push(su);
        }
    }
    (sp.into_iter().map(|x| x.unwrap_or(0)).collect(), fp)
}

/// Decompila la función que contiene `addr`.
pub fn decompile(img: &MachO, an: &Analysis, addr: Va) -> Result<Decompiled, String> {
    if !matches!(img.arch(), reva_core::Arch::Arm64 | reva_core::Arch::Arm64e) {
        return Err(format!(
            "el decompilador soporta ARM64 (este binario es {})",
            img.arch()
        ));
    }
    let f = an
        .function_containing(addr)
        .ok_or_else(|| format!("{addr:#x} no pertenece a ninguna función"))?;
    let cx = Ctx {
        img,
        an,
        arity_cache: RefCell::new(HashMap::new()),
        in_progress: RefCell::new(HashSet::new()),
    };
    let g = Graph::build(&cx, f);
    if g.blocks.is_empty() {
        return Err("función sin bloques".into());
    }
    let live = g.liveness(&cx);
    let params = live.live_in.first().map_or(0, |s| {
        (0..8u8)
            .rev()
            .find(|r| s.contains(r))
            .map_or(0, |r| r as usize + 1)
    });
    // Registros escritos explícitamente (o resultado de llamada usado).
    let mut explicit_defs: HashSet<Reg> = HashSet::new();
    for (bi, b) in g.blocks.iter().enumerate() {
        for l in &b.body {
            for op in &l.ops {
                match op {
                    I::Set(r, ..) => {
                        explicit_defs.insert(*r);
                    }
                    I::Call(_) | I::Svc(_) => {
                        explicit_defs.insert(0);
                    }
                    I::Asm(_, d) => explicit_defs.extend(d.iter().copied()),
                    _ => {}
                }
            }
        }
        let _ = bi;
    }
    let (sp, fp) = stack_offsets(&g);
    let mut def_count: HashMap<Reg, usize> = HashMap::new();
    let mut const_def: HashMap<Reg, u64> = HashMap::new();
    for b in &g.blocks {
        for l in &b.body {
            for op in &l.ops {
                if let I::Set(r, R::Load { addr, .. }, _) = op {
                    if (19..=30).contains(r) && sp_based(addr) {
                        continue;
                    }
                }
                let (_, d) = lift::uses_defs(op, 0, false);
                for r in d {
                    *def_count.entry(r).or_default() += 1;
                }
                if let I::Set(r, R::Const(c), _) = op {
                    const_def.insert(*r, *c);
                }
            }
        }
    }
    let const_regs: HashMap<Reg, u64> = const_def
        .into_iter()
        .filter(|(r, _)| {
            def_count.get(r) == Some(&1) && *r != SP && *r != 29 && *r != 30 && *r < 31
        })
        .collect();
    let mut fx = Fn {
        cx: &cx,
        params,
        const_regs,
        explicit_defs,
        saved: HashMap::new(),
        locals: BTreeSet::new(),
        addr_taken: BTreeSet::new(),
        vars: BTreeSet::new(),
        warnings: Vec::new(),
    };
    // Orden RPO (los predecesores primero, para propagar los flags).
    let n = g.blocks.len();
    let mut order = structure::rpo(n, 0, &|i| g.succs(i));
    let mut seen: Vec<bool> = vec![false; n];
    for &i in &order {
        seen[i] = true;
    }
    order.extend((0..n).filter(|i| !seen[*i]));
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        for s2 in g.succs(i) {
            preds[s2].push(i);
        }
    }
    let mut slots: Vec<Option<BlockOut>> = (0..n).map(|_| None).collect();
    let mut flags_out: Vec<Option<FlagSt>> = vec![None; n];
    for bi in order {
        let fin = if live.live_in[bi].contains(&FLAGS) {
            preds[bi].iter().find_map(|p| flags_out[*p].clone())
        } else {
            None
        };
        let (o, fo) = fx.run_block(
            &g,
            &live,
            bi,
            sp.get(bi).copied().unwrap_or(0),
            fp.get(bi).copied().flatten(),
            fin,
        );
        slots[bi] = Some(o);
        flags_out[bi] = fo;
    }
    let mut outs: Vec<BlockOut> = slots
        .into_iter()
        .map(|o| {
            o.unwrap_or(BlockOut {
                stmts: vec![],
                term: TermE::Stop,
            })
        })
        .collect();
    // ¿Devuelve valor?
    let a1 = E::var("a1");
    let void = outs.iter().all(|o| match &o.term {
        TermE::Tail(_, false) => false,
        TermE::Ret(Some(e)) => {
            *e == a1 && !fx.explicit_defs.contains(&0)
                || matches!(e, E::Entry(_))
                || (params == 0 && *e == E::var("v0") && !fx.explicit_defs.contains(&0))
        }
        _ => true,
    }) || outs
        .iter()
        .all(|o| !matches!(o.term, TermE::Ret(_) | TermE::Tail(_, false)));
    if void {
        for o in &mut outs {
            if let TermE::Ret(e) = &mut o.term {
                *e = None;
            }
        }
    }
    let body = structure::structure(&g, outs);
    // Nombres usados.
    let mut used = BTreeSet::new();
    structure::collect(&body, &mut |e| {
        collect_expr(e, &mut used, &mut fx.locals, &mut fx.addr_taken)
    });
    let name = cx
        .cname(f.start)
        .unwrap_or_else(|| format!("sub_{:X}", f.start));
    let ps: Vec<String> = (0..params).map(|i| format!("__int64 a{}", i + 1)).collect();
    let signature = format!(
        "{} __fastcall {}({})",
        if void { "void" } else { "__int64" },
        name,
        if ps.is_empty() {
            "void".to_string()
        } else {
            ps.join(", ")
        }
    );
    let mut lines = vec![
        DLine {
            text: format!(
                "// {} — {}",
                an.name(f.start).unwrap_or(&name),
                reva_core::i18n::tr(
                    "pseudo-C generado por Reva (ARM64)",
                    "pseudo-C generated by Reva (ARM64)"
                )
            ),
            addr: None,
        },
        DLine {
            text: signature.clone(),
            addr: Some(f.start),
        },
        DLine {
            text: "{".into(),
            addr: None,
        },
    ];
    // Declaraciones.
    let mut decl = Vec::new();
    for v in used.iter().filter(|v| {
        (v.starts_with('v') || v.starts_with('t') || v.starts_with('q'))
            && v.get(1..)
                .is_some_and(|x| x.chars().all(|c| c.is_ascii_digit()))
    }) {
        decl.push(if v.starts_with('q') {
            format!("  __int128 {v};")
        } else {
            format!("  __int64 {v};")
        });
    }
    let locs: Vec<i64> = fx.locals.iter().copied().filter(|o| *o < 0).collect();
    for (k, o) in locs.iter().enumerate() {
        let next = locs.get(k + 1).copied().unwrap_or(0);
        if fx.saved.contains_key(o) {
            continue;
        }
        if fx.addr_taken.contains(o) {
            decl.push(format!(
                "  char {}[{}];",
                expr::local_name(*o),
                (next - o).max(1)
            ));
        } else {
            decl.push(format!("  __int64 {};", expr::local_name(*o)));
        }
    }
    let had_decl = !decl.is_empty();
    for d in decl {
        lines.push(DLine {
            text: d,
            addr: None,
        });
    }
    if had_decl {
        lines.push(DLine {
            text: String::new(),
            addr: None,
        });
    }
    structure::print(&body, 1, &cx, &mut lines);
    lines.push(DLine {
        text: "}".into(),
        addr: None,
    });
    let mut warnings = fx.warnings;
    if lines.iter().any(|l| l.text.contains("__asm__")) {
        warnings.push(
            reva_core::i18n::tr(
                "hay instrucciones sin traducir (se muestran como __asm__)",
                "some instructions were not translated (shown as __asm__)",
            )
            .into(),
        );
    }
    Ok(Decompiled {
        function: f.start,
        name,
        signature,
        lines,
        warnings,
    })
}

fn collect_expr(
    e: &E,
    used: &mut BTreeSet<String>,
    locals: &mut BTreeSet<i64>,
    taken: &mut BTreeSet<i64>,
) {
    match e {
        E::Var(v) => {
            used.insert(v.clone());
        }
        E::Sp(o) => {
            locals.insert(*o);
            taken.insert(*o);
        }
        E::Load { addr, .. } => {
            if let E::Sp(o) = **addr {
                locals.insert(o);
            } else {
                collect_expr(addr, used, locals, taken);
            }
        }
        E::Bin(_, a, b) | E::Cmp { a, b, .. } => {
            collect_expr(a, used, locals, taken);
            collect_expr(b, used, locals, taken);
        }
        E::Neg(x) | E::Not(x) | E::LNot(x) | E::Cast { e: x, .. } => {
            collect_expr(x, used, locals, taken)
        }
        E::Ite(a, b, c) => {
            collect_expr(a, used, locals, taken);
            collect_expr(b, used, locals, taken);
            collect_expr(c, used, locals, taken);
        }
        E::Call(f, a) => {
            collect_expr(f, used, locals, taken);
            for x in a {
                collect_expr(x, used, locals, taken);
            }
        }
        E::Msg { recv, args, .. } => {
            collect_expr(recv, used, locals, taken);
            for x in args {
                collect_expr(x, used, locals, taken);
            }
        }
        _ => {}
    }
}
