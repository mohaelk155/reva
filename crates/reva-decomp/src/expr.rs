//! Expresiones del pseudo-C: árbol, simplificación y impresión con precedencias.

use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    SDiv,
    UDiv,
    And,
    Or,
    Xor,
    Shl,
    Lsr,
    Asr,
    Ror,
    LAnd,
    LOr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    pub fn invert(self) -> Self {
        match self {
            Cmp::Eq => Cmp::Ne,
            Cmp::Ne => Cmp::Eq,
            Cmp::Lt => Cmp::Ge,
            Cmp::Ge => Cmp::Lt,
            Cmp::Gt => Cmp::Le,
            Cmp::Le => Cmp::Gt,
        }
    }
    fn text(self) -> &'static str {
        match self {
            Cmp::Eq => "==",
            Cmp::Ne => "!=",
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Ge => ">=",
        }
    }
}

/// Expresión.
#[derive(Debug, Clone, PartialEq)]
pub enum E {
    Const(u64),
    /// Variable con nombre (`a1`, `v8`, `var_20`…).
    Var(String),
    /// Valor de entrada de un registro preservado (solo para detectar guardados).
    Entry(u8),
    /// `sp` de entrada + desplazamiento (dirección en la pila).
    Sp(i64),
    /// Texto ya formateado (strings, símbolos, `@selector(...)`).
    Raw(String),
    Load {
        addr: Box<E>,
        size: u8,
        signed: bool,
    },
    Bin(Bin, Box<E>, Box<E>),
    Neg(Box<E>),
    Not(Box<E>),
    LNot(Box<E>),
    /// Comparación; `bits32` + `signed` deciden el cast de los operandos.
    Cmp {
        op: Cmp,
        signed: bool,
        bits32: bool,
        a: Box<E>,
        b: Box<E>,
    },
    Ite(Box<E>, Box<E>, Box<E>),
    /// Extensión/truncado: `(uint8_t)x`, `(int)x`…
    Cast {
        bits: u8,
        signed: bool,
        e: Box<E>,
    },
    Call(Box<E>, Vec<E>),
    /// Mensaje ObjC: `[recv sel:arg …]`.
    Msg {
        recv: Box<E>,
        sel: String,
        args: Vec<E>,
    },
    /// Valor desconocido (instrucción no modelada).
    Unknown(String),
}

impl E {
    pub fn var(s: impl Into<String>) -> E {
        E::Var(s.into())
    }
    pub fn bin(op: Bin, a: E, b: E) -> E {
        simplify_bin(op, a, b)
    }
    pub fn lnot(self) -> E {
        match self {
            E::LNot(e) => *e,
            E::Cmp {
                op,
                signed,
                bits32,
                a,
                b,
            } => E::Cmp {
                op: op.invert(),
                signed,
                bits32,
                a,
                b,
            },
            E::Bin(Bin::LAnd, a, b) => E::Bin(Bin::LOr, Box::new(a.lnot()), Box::new(b.lnot())),
            E::Bin(Bin::LOr, a, b) => E::Bin(Bin::LAnd, Box::new(a.lnot()), Box::new(b.lnot())),
            E::Const(c) => E::Const(u64::from(c == 0)),
            e => E::LNot(Box::new(e)),
        }
    }
    /// Profundidad del árbol (para no generar expresiones gigantes).
    pub fn depth(&self) -> usize {
        match self {
            E::Load { addr, .. } => 1 + addr.depth(),
            E::Bin(_, a, b) | E::Cmp { a, b, .. } => 1 + a.depth().max(b.depth()),
            E::Neg(e) | E::Not(e) | E::LNot(e) | E::Cast { e, .. } => 1 + e.depth(),
            E::Ite(a, b, c) => 1 + a.depth().max(b.depth()).max(c.depth()),
            E::Call(f, a) => 1 + a.iter().map(E::depth).max().unwrap_or(0).max(f.depth()),
            E::Msg { recv, args, .. } => {
                1 + args
                    .iter()
                    .map(E::depth)
                    .max()
                    .unwrap_or(0)
                    .max(recv.depth())
            }
            _ => 1,
        }
    }
    /// ¿Lee memoria o llama a algo? (no se puede mover más allá de un store/llamada)
    pub fn has_effect_dep(&self) -> bool {
        match self {
            E::Load { .. } | E::Call(..) | E::Msg { .. } => true,
            E::Bin(_, a, b) | E::Cmp { a, b, .. } => a.has_effect_dep() || b.has_effect_dep(),
            E::Neg(e) | E::Not(e) | E::LNot(e) | E::Cast { e, .. } => e.has_effect_dep(),
            E::Ite(a, b, c) => a.has_effect_dep() || b.has_effect_dep() || c.has_effect_dep(),
            _ => false,
        }
    }
    pub fn mentions(&self, v: &str) -> bool {
        match self {
            E::Var(n) => n == v,
            E::Load { addr, .. } => addr.mentions(v),
            E::Bin(_, a, b) | E::Cmp { a, b, .. } => a.mentions(v) || b.mentions(v),
            E::Neg(e) | E::Not(e) | E::LNot(e) | E::Cast { e, .. } => e.mentions(v),
            E::Ite(a, b, c) => a.mentions(v) || b.mentions(v) || c.mentions(v),
            E::Call(f, a) => f.mentions(v) || a.iter().any(|x| x.mentions(v)),
            E::Msg { recv, args, .. } => recv.mentions(v) || args.iter().any(|x| x.mentions(v)),
            _ => false,
        }
    }
    pub fn as_const(&self) -> Option<u64> {
        match self {
            E::Const(c) => Some(*c),
            _ => None,
        }
    }
}

fn mask(bits: u8) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    }
}

pub fn simplify_bin(op: Bin, a: E, b: E) -> E {
    use Bin::*;
    // Plegado de constantes.
    if let (E::Const(x), E::Const(y)) = (&a, &b) {
        let (x, y) = (*x, *y);
        let v = match op {
            Add => Some(x.wrapping_add(y)),
            Sub => Some(x.wrapping_sub(y)),
            Mul => Some(x.wrapping_mul(y)),
            And => Some(x & y),
            Or => Some(x | y),
            Xor => Some(x ^ y),
            Shl if y < 64 => Some(x << y),
            Lsr if y < 64 => Some(x >> y),
            _ => None,
        };
        if let Some(v) = v {
            return E::Const(v);
        }
    }
    // Aritmética de pila.
    match (op, &a, &b) {
        (Add, E::Sp(o), E::Const(c)) => return E::Sp(o.wrapping_add(*c as i64)),
        (Sub, E::Sp(o), E::Const(c)) => return E::Sp(o.wrapping_sub(*c as i64)),
        _ => {}
    }
    match (op, &b) {
        (Add | Sub | Or | Xor | Shl | Lsr | Asr | Ror, E::Const(0)) => return a,
        (Mul | SDiv | UDiv, E::Const(1)) => return a,
        (Mul | And, E::Const(0)) => return E::Const(0),
        (And, E::Const(u64::MAX)) => return a,
        _ => {}
    }
    match (op, &a) {
        (Add | Or | Xor, E::Const(0)) => return b,
        (Mul, E::Const(1)) => return b,
        _ => {}
    }
    // x + (-c) → x - c ; x - (-c) → x + c
    if let E::Const(c) = b {
        if (op == Add || op == Sub) && (c as i64) < 0 && (c as i64) > -0x1_0000_0000 {
            let nop = if op == Add { Sub } else { Add };
            return simplify_bin(nop, a, E::Const((c as i64).unsigned_abs()));
        }
        // (x ± c1) ± c2
        if op == Add || op == Sub {
            if let E::Bin(inner @ (Add | Sub), x, y) = &a {
                if let E::Const(c1) = **y {
                    let s1 = if *inner == Add {
                        c1 as i64
                    } else {
                        (c1 as i64).wrapping_neg()
                    };
                    let s2 = if op == Add {
                        c as i64
                    } else {
                        (c as i64).wrapping_neg()
                    };
                    let t = s1.wrapping_add(s2);
                    return if t >= 0 {
                        simplify_bin(Add, (**x).clone(), E::Const(t as u64))
                    } else {
                        simplify_bin(Sub, (**x).clone(), E::Const(t.unsigned_abs()))
                    };
                }
            }
        }
    }
    E::Bin(op, Box::new(a), Box::new(b))
}

/// Información para imprimir nombres de datos.
pub trait Namer {
    /// Texto para una constante que parece una dirección (string, símbolo…).
    fn addr(&self, v: u64) -> Option<String>;
}

pub struct NoNames;
impl Namer for NoNames {
    fn addr(&self, _: u64) -> Option<String> {
        None
    }
}

fn prec(e: &E) -> u8 {
    match e {
        E::Bin(op, ..) => match op {
            Bin::Mul | Bin::SDiv | Bin::UDiv => 13,
            Bin::Add | Bin::Sub => 12,
            Bin::Shl | Bin::Lsr | Bin::Asr | Bin::Ror => 11,
            Bin::And => 8,
            Bin::Xor => 7,
            Bin::Or => 6,
            Bin::LAnd => 5,
            Bin::LOr => 4,
        },
        E::Cmp {
            op: Cmp::Eq | Cmp::Ne,
            ..
        } => 9,
        E::Cmp { .. } => 10,
        E::Ite(..) => 3,
        E::Neg(_) | E::Not(_) | E::LNot(_) | E::Cast { .. } | E::Load { .. } => 14,
        E::Sp(_) => 14,
        E::Const(c) if (*c as i64) < 0 && (*c as i64) > -0x10000 => 14,
        _ => 16,
    }
}

pub fn type_name(bits: u8, signed: bool) -> &'static str {
    match (bits, signed) {
        (8, false) => "_BYTE",
        (8, true) => "char",
        (16, false) => "_WORD",
        (16, true) => "__int16",
        (32, false) => "_DWORD",
        (32, true) => "int",
        (128, _) => "_OWORD",
        _ => "_QWORD",
    }
}

fn cast_name(bits: u8, signed: bool) -> &'static str {
    match (bits, signed) {
        (8, false) => "unsigned __int8",
        (8, true) => "char",
        (16, false) => "unsigned __int16",
        (16, true) => "__int16",
        (32, false) => "unsigned int",
        (32, true) => "int",
        (_, false) => "unsigned __int64",
        (_, true) => "__int64",
    }
}

pub fn konst(c: u64) -> String {
    let s = c as i64;
    if (-0x10000..0).contains(&s) {
        format!("-{}", s.unsigned_abs())
    } else if c < 0x100 || (c < 0x10000 && c.is_multiple_of(100)) {
        c.to_string()
    } else {
        format!("{c:#x}")
    }
}

pub fn local_name(off: i64) -> String {
    if off < 0 {
        format!("var_{:X}", off.unsigned_abs())
    } else {
        format!("arg_{off:X}")
    }
}

pub fn render(e: &E, n: &dyn Namer) -> String {
    let mut s = String::new();
    put(&mut s, e, n, 0);
    s
}

fn wrap(out: &mut String, e: &E, n: &dyn Namer, min: u8) {
    if prec(e) < min {
        out.push('(');
        put(out, e, n, 0);
        out.push(')');
    } else {
        put(out, e, n, min);
    }
}

fn put(out: &mut String, e: &E, n: &dyn Namer, _ctx: u8) {
    match e {
        E::Const(c) => match n.addr(*c) {
            Some(t) => out.push_str(&t),
            None => out.push_str(&konst(*c)),
        },
        E::Var(v) => out.push_str(v),
        E::Entry(r) => {
            let _ = write!(out, "x{r}");
        }
        E::Raw(t) => out.push_str(t),
        E::Unknown(t) => {
            let _ = write!(out, "__asm__(\"{t}\")");
        }
        E::Sp(o) => {
            out.push('&');
            out.push_str(&local_name(*o));
        }
        E::Load { addr, size, signed } => {
            if let E::Sp(o) = **addr {
                out.push_str(&local_name(o));
                return;
            }
            if let E::Const(c) = **addr {
                if let Some(t) = n.addr(c) {
                    // Variable global con nombre.
                    if let Some(name) = t.strip_prefix('&') {
                        out.push_str(name);
                        return;
                    }
                    let _ = write!(out, "*({} *){t}", type_name(*size, *signed));
                    return;
                }
            }
            let _ = write!(out, "*({} *)", type_name(*size, *signed));
            wrap(out, addr, n, 14);
        }
        E::Bin(op, a, b) => {
            let p = prec(e);
            let sym = match op {
                Bin::Add => "+",
                Bin::Sub => "-",
                Bin::Mul => "*",
                Bin::SDiv | Bin::UDiv => "/",
                Bin::And => "&",
                Bin::Or => "|",
                Bin::Xor => "^",
                Bin::Shl => "<<",
                Bin::Lsr | Bin::Asr => ">>",
                Bin::Ror => "__ROR__",
                Bin::LAnd => "&&",
                Bin::LOr => "||",
            };
            if *op == Bin::Ror {
                out.push_str("__ROR8__(");
                put(out, a, n, 0);
                out.push_str(", ");
                put(out, b, n, 0);
                out.push(')');
                return;
            }
            if *op == Bin::Asr {
                out.push_str("(__int64)");
                wrap(out, a, n, 15);
            } else if *op == Bin::UDiv {
                out.push_str("(unsigned __int64)");
                wrap(out, a, n, 15);
            } else {
                wrap(out, a, n, p);
            }
            let _ = write!(out, " {sym} ");
            wrap(out, b, n, p + 1);
        }
        E::Neg(a) => {
            out.push('-');
            wrap(out, a, n, 14);
        }
        E::Not(a) => {
            out.push('~');
            wrap(out, a, n, 14);
        }
        E::LNot(a) => {
            out.push('!');
            wrap(out, a, n, 14);
        }
        E::Cmp {
            op,
            signed,
            bits32,
            a,
            b,
        } => {
            let p = prec(e);
            let ordered = !matches!(op, Cmp::Eq | Cmp::Ne);
            let cast = |out: &mut String, x: &E| {
                let need = ordered && (*bits32 || !*signed) && !matches!(x, E::Const(_));
                if need {
                    let _ = write!(
                        out,
                        "({})",
                        cast_name(if *bits32 { 32 } else { 64 }, *signed)
                    );
                    wrap(out, x, n, 15);
                } else {
                    wrap(out, x, n, p + 1);
                }
            };
            cast(out, a);
            let _ = write!(out, " {} ", op.text());
            match **b {
                E::Const(c) if *bits32 && *signed => {
                    out.push_str(&konst(c as u32 as i32 as i64 as u64))
                }
                _ => cast(out, b),
            }
        }
        E::Ite(c, a, b) => {
            wrap(out, c, n, 4);
            out.push_str(" ? ");
            wrap(out, a, n, 4);
            out.push_str(" : ");
            wrap(out, b, n, 3);
        }
        E::Cast { bits, signed, e: x } => {
            if let E::Const(c) = **x {
                out.push_str(&konst(c & mask(*bits)));
                return;
            }
            let _ = write!(out, "({})", cast_name(*bits, *signed));
            wrap(out, x, n, 14);
        }
        E::Call(f, args) => {
            match &**f {
                E::Raw(_) | E::Var(_) => put(out, f, n, 16),
                E::Const(c) => match n.addr(*c) {
                    Some(t) => out.push_str(t.trim_start_matches('&')),
                    None => {
                        let _ = write!(out, "sub_{c:X}");
                    }
                },
                other => {
                    out.push_str("(*(void (**)(void))");
                    wrap(out, other, n, 14);
                    out.push(')');
                }
            }
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                put(out, a, n, 0);
            }
            out.push(')');
        }
        E::Msg { recv, sel, args } => {
            out.push('[');
            wrap(out, recv, n, 15);
            let parts: Vec<&str> = sel.split(':').filter(|p| !p.is_empty()).collect();
            if args.is_empty() || parts.len() != args.len() {
                let _ = write!(out, " {sel}");
                for a in args {
                    out.push_str(", ");
                    put(out, a, n, 0);
                }
            } else {
                for (p, a) in parts.iter().zip(args) {
                    let _ = write!(out, " {p}:");
                    put(out, a, n, 3);
                }
            }
            out.push(']');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplify_and_print() {
        let v = E::var("v8");
        let e = E::bin(
            Bin::Add,
            E::bin(Bin::Add, v.clone(), E::Const(4)),
            E::Const(u64::MAX - 1),
        );
        assert_eq!(render(&e, &NoNames), "v8 + 2");
        let e = E::bin(
            Bin::Mul,
            E::bin(Bin::Add, v.clone(), E::Const(1)),
            E::Const(3),
        );
        assert_eq!(render(&e, &NoNames), "(v8 + 1) * 3");
        let c = E::Cmp {
            op: Cmp::Lt,
            signed: true,
            bits32: true,
            a: Box::new(v.clone()),
            b: Box::new(E::Const(10)),
        };
        assert_eq!(render(&c, &NoNames), "(int)v8 < 10");
        assert_eq!(render(&c.lnot(), &NoNames), "(int)v8 >= 10");
        let l = E::Load {
            addr: Box::new(E::Sp(-0x20)),
            size: 64,
            signed: false,
        };
        assert_eq!(render(&l, &NoNames), "var_20");
        let l = E::Load {
            addr: Box::new(E::bin(Bin::Add, v, E::Const(8))),
            size: 8,
            signed: false,
        };
        assert_eq!(render(&l, &NoNames), "*(_BYTE *)(v8 + 8)");
    }
}
