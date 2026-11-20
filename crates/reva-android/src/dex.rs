//! Formato DEX (v035–v041): cadenas, tipos, prototipos, campos, métodos,
//! clases, código Dalvik (desensamblado y referencias).

use reva_artifacts::util::Rd;
use serde::Serialize;

pub struct Dex<'a> {
    pub b: &'a [u8],
    pub version: String,
    pub strings: Vec<u32>,
    pub types: Vec<u32>,
    pub protos: Vec<(u32, u32, u32)>,
    pub fields: Vec<(u16, u16, u32)>,
    pub methods: Vec<(u16, u16, u32)>,
    pub classes: Vec<ClassDef>,
    pub warnings: Vec<String>,
}

#[derive(Clone)]
pub struct ClassDef {
    pub class: u32,
    pub access: u32,
    pub superclass: u32,
    pub interfaces_off: u32,
    pub source: u32,
    pub data_off: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct EncMethod {
    pub idx: u32,
    pub access: u32,
    pub code_off: u32,
    pub direct: bool,
}

pub fn is_dex(b: &[u8]) -> bool {
    b.len() >= 0x70 && b.starts_with(b"dex\n") && b.get(7) == Some(&0)
}

impl<'a> Dex<'a> {
    pub fn parse(b: &'a [u8]) -> Result<Dex<'a>, String> {
        if !is_dex(b) {
            return Err("no es un DEX (magic dex\\n0xx)".into());
        }
        let version = String::from_utf8_lossy(&b[4..7]).into_owned();
        let mut h = Rd::at(b, 0x38);
        let mut pair = || {
            (
                h.u32le().unwrap_or(0) as usize,
                h.u32le().unwrap_or(0) as usize,
            )
        };
        let (ns, os) = pair();
        let (nt, ot) = pair();
        let (np, op) = pair();
        let (nf, of) = pair();
        let (nm, om) = pair();
        let (nc, oc) = pair();
        let mut warnings = Vec::new();
        let lim = |n: usize, sz: usize, o: usize, what: &str, w: &mut Vec<String>| -> usize {
            let max = b.len().saturating_sub(o) / sz;
            if n > max {
                w.push(format!(
                    "tabla {what} truncada ({n} declarados, {max} legibles)"
                ));
                max
            } else {
                n
            }
        };
        let ns = lim(ns, 4, os, "string_ids", &mut warnings);
        let nt = lim(nt, 4, ot, "type_ids", &mut warnings);
        let np = lim(np, 12, op, "proto_ids", &mut warnings);
        let nf = lim(nf, 8, of, "field_ids", &mut warnings);
        let nm = lim(nm, 8, om, "method_ids", &mut warnings);
        let nc = lim(nc, 32, oc, "class_defs", &mut warnings);
        let rd32 = |o: usize| -> u32 {
            b.get(o..o + 4)
                .map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
        };
        let rd16 = |o: usize| -> u16 {
            b.get(o..o + 2)
                .map_or(0, |x| u16::from_le_bytes([x[0], x[1]]))
        };
        let strings = (0..ns).map(|k| rd32(os + 4 * k)).collect();
        let types = (0..nt).map(|k| rd32(ot + 4 * k)).collect();
        let protos = (0..np)
            .map(|k| {
                (
                    rd32(op + 12 * k),
                    rd32(op + 12 * k + 4),
                    rd32(op + 12 * k + 8),
                )
            })
            .collect();
        let fields = (0..nf)
            .map(|k| (rd16(of + 8 * k), rd16(of + 8 * k + 2), rd32(of + 8 * k + 4)))
            .collect();
        let methods = (0..nm)
            .map(|k| (rd16(om + 8 * k), rd16(om + 8 * k + 2), rd32(om + 8 * k + 4)))
            .collect();
        let classes = (0..nc)
            .map(|k| {
                let o = oc + 32 * k;
                ClassDef {
                    class: rd32(o),
                    access: rd32(o + 4),
                    superclass: rd32(o + 8),
                    interfaces_off: rd32(o + 12),
                    source: rd32(o + 16),
                    data_off: rd32(o + 24),
                }
            })
            .collect();
        Ok(Dex {
            b,
            version,
            strings,
            types,
            protos,
            fields,
            methods,
            classes,
            warnings,
        })
    }

    pub fn string(&self, idx: u32) -> String {
        let Some(&off) = self.strings.get(idx as usize) else {
            return String::new();
        };
        let mut r = Rd::at(self.b, off as usize);
        let Some(_len) = r.uleb() else {
            return String::new();
        };
        let start = r.pos;
        let end = self
            .b
            .get(start..)
            .and_then(|s| s.iter().position(|&c| c == 0))
            .map_or(self.b.len(), |e| start + e.min(1 << 16));
        mutf8(self.b.get(start..end).unwrap_or(&[]))
    }

    pub fn type_desc(&self, idx: u32) -> String {
        self.types
            .get(idx as usize)
            .map(|&s| self.string(s))
            .unwrap_or_else(|| format!("type@{idx}"))
    }

    pub fn type_list(&self, off: u32) -> Vec<String> {
        if off == 0 {
            return vec![];
        }
        let mut r = Rd::at(self.b, off as usize);
        let n = r.u32le().unwrap_or(0).min(256);
        (0..n)
            .filter_map(|_| r.u16le())
            .map(|t| self.type_desc(u32::from(t)))
            .collect()
    }

    pub fn proto(&self, idx: u32) -> String {
        let Some(&(_, ret, params)) = self.protos.get(idx as usize) else {
            return "(?)?".into();
        };
        format!(
            "({}){}",
            self.type_list(params).join(""),
            self.type_desc(ret)
        )
    }

    /// `Lpkg/Clase;->nombre(params)ret`
    pub fn method_ref(&self, idx: u32) -> String {
        let Some(&(c, p, n)) = self.methods.get(idx as usize) else {
            return format!("method@{idx}");
        };
        format!(
            "{}->{}{}",
            self.type_desc(u32::from(c)),
            self.string(n),
            self.proto(u32::from(p))
        )
    }

    pub fn field_ref(&self, idx: u32) -> String {
        let Some(&(c, t, n)) = self.fields.get(idx as usize) else {
            return format!("field@{idx}");
        };
        format!(
            "{}->{}:{}",
            self.type_desc(u32::from(c)),
            self.string(n),
            self.type_desc(u32::from(t))
        )
    }

    /// Métodos de una clase (class_data_item).
    pub fn class_methods(&self, c: &ClassDef) -> (usize, Vec<EncMethod>) {
        if c.data_off == 0 {
            return (0, vec![]);
        }
        let mut r = Rd::at(self.b, c.data_off as usize);
        let (Some(sf), Some(inf), Some(dm), Some(vm)) = (r.uleb(), r.uleb(), r.uleb(), r.uleb())
        else {
            return (0, vec![]);
        };
        for _ in 0..(sf + inf).min(1_000_000) {
            if r.uleb().is_none() || r.uleb().is_none() {
                return (0, vec![]);
            }
        }
        let mut out = Vec::new();
        for (count, direct) in [(dm, true), (vm, false)] {
            let mut idx = 0u32;
            for _ in 0..count.min(1_000_000) {
                let (Some(d), Some(a), Some(co)) = (r.uleb(), r.uleb(), r.uleb()) else {
                    return ((sf + inf) as usize, out);
                };
                idx = idx.wrapping_add(d as u32);
                out.push(EncMethod {
                    idx,
                    access: a as u32,
                    code_off: co as u32,
                    direct,
                });
            }
        }
        ((sf + inf) as usize, out)
    }

    /// (registros, ins, outs, tries, unidades de código)
    pub fn code(&self, off: u32) -> Option<(u16, u16, u16, u16, &'a [u8])> {
        if off == 0 {
            return None;
        }
        let mut r = Rd::at(self.b, off as usize);
        let regs = r.u16le()?;
        let ins = r.u16le()?;
        let outs = r.u16le()?;
        let tries = r.u16le()?;
        let _dbg = r.u32le()?;
        let n = r.u32le()? as usize;
        let insns = r.bytes(n.checked_mul(2)?)?;
        Some((regs, ins, outs, tries, insns))
    }
}

/// MUTF-8 → String (incluye el NUL codificado 0xC0 0x80 y pares sustitutos).
pub fn mutf8(b: &[u8]) -> String {
    let mut u16s: Vec<u16> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c < 0x80 {
            u16s.push(u16::from(c));
            i += 1;
        } else if c & 0xe0 == 0xc0 && i + 1 < b.len() {
            u16s.push((u16::from(c & 0x1f) << 6) | u16::from(b[i + 1] & 0x3f));
            i += 2;
        } else if c & 0xf0 == 0xe0 && i + 2 < b.len() {
            u16s.push(
                (u16::from(c & 0x0f) << 12)
                    | (u16::from(b[i + 1] & 0x3f) << 6)
                    | u16::from(b[i + 2] & 0x3f),
            );
            i += 3;
        } else {
            u16s.push(0xfffd);
            i += 1;
        }
    }
    String::from_utf16_lossy(&u16s)
}

/// Descriptor → nombre Java (`Lcom/x/Y;` → `com.x.Y`).
pub fn java_name(d: &str) -> String {
    let dims = d.chars().take_while(|&c| c == '[').count();
    let base = &d[dims..];
    let n = match base {
        "V" => "void".into(),
        "Z" => "boolean".into(),
        "B" => "byte".into(),
        "S" => "short".into(),
        "C" => "char".into(),
        "I" => "int".into(),
        "J" => "long".into(),
        "F" => "float".into(),
        "D" => "double".into(),
        _ => base
            .trim_start_matches('L')
            .trim_end_matches(';')
            .replace('/', "."),
    };
    format!("{n}{}", "[]".repeat(dims))
}

/// Formato de cada opcode: (nombre, unidades, tipo de referencia)
/// ref: 0 ninguna, 1 string, 2 type, 3 field, 4 method, 5 proto/call site/method handle
pub fn op_info(op: u8) -> (&'static str, usize, u8) {
    match op {
        0x00 => ("nop", 1, 0),
        0x01 => ("move", 1, 0),
        0x02 => ("move/from16", 2, 0),
        0x03 => ("move/16", 3, 0),
        0x04 => ("move-wide", 1, 0),
        0x05 => ("move-wide/from16", 2, 0),
        0x06 => ("move-wide/16", 3, 0),
        0x07 => ("move-object", 1, 0),
        0x08 => ("move-object/from16", 2, 0),
        0x09 => ("move-object/16", 3, 0),
        0x0a => ("move-result", 1, 0),
        0x0b => ("move-result-wide", 1, 0),
        0x0c => ("move-result-object", 1, 0),
        0x0d => ("move-exception", 1, 0),
        0x0e => ("return-void", 1, 0),
        0x0f => ("return", 1, 0),
        0x10 => ("return-wide", 1, 0),
        0x11 => ("return-object", 1, 0),
        0x12 => ("const/4", 1, 0),
        0x13 => ("const/16", 2, 0),
        0x14 => ("const", 3, 0),
        0x15 => ("const/high16", 2, 0),
        0x16 => ("const-wide/16", 2, 0),
        0x17 => ("const-wide/32", 3, 0),
        0x18 => ("const-wide", 5, 0),
        0x19 => ("const-wide/high16", 2, 0),
        0x1a => ("const-string", 2, 1),
        0x1b => ("const-string/jumbo", 3, 1),
        0x1c => ("const-class", 2, 2),
        0x1d => ("monitor-enter", 1, 0),
        0x1e => ("monitor-exit", 1, 0),
        0x1f => ("check-cast", 2, 2),
        0x20 => ("instance-of", 2, 2),
        0x21 => ("array-length", 1, 0),
        0x22 => ("new-instance", 2, 2),
        0x23 => ("new-array", 2, 2),
        0x24 => ("filled-new-array", 3, 2),
        0x25 => ("filled-new-array/range", 3, 2),
        0x26 => ("fill-array-data", 3, 0),
        0x27 => ("throw", 1, 0),
        0x28 => ("goto", 1, 0),
        0x29 => ("goto/16", 2, 0),
        0x2a => ("goto/32", 3, 0),
        0x2b => ("packed-switch", 3, 0),
        0x2c => ("sparse-switch", 3, 0),
        0x2d..=0x31 => (
            [
                "cmpl-float",
                "cmpg-float",
                "cmpl-double",
                "cmpg-double",
                "cmp-long",
            ][usize::from(op - 0x2d)],
            2,
            0,
        ),
        0x32..=0x37 => (
            ["if-eq", "if-ne", "if-lt", "if-ge", "if-gt", "if-le"][usize::from(op - 0x32)],
            2,
            0,
        ),
        0x38..=0x3d => (
            ["if-eqz", "if-nez", "if-ltz", "if-gez", "if-gtz", "if-lez"][usize::from(op - 0x38)],
            2,
            0,
        ),
        0x44..=0x51 => (
            [
                "aget",
                "aget-wide",
                "aget-object",
                "aget-boolean",
                "aget-byte",
                "aget-char",
                "aget-short",
                "aput",
                "aput-wide",
                "aput-object",
                "aput-boolean",
                "aput-byte",
                "aput-char",
                "aput-short",
            ][usize::from(op - 0x44)],
            2,
            0,
        ),
        0x52..=0x5f => (
            [
                "iget",
                "iget-wide",
                "iget-object",
                "iget-boolean",
                "iget-byte",
                "iget-char",
                "iget-short",
                "iput",
                "iput-wide",
                "iput-object",
                "iput-boolean",
                "iput-byte",
                "iput-char",
                "iput-short",
            ][usize::from(op - 0x52)],
            2,
            3,
        ),
        0x60..=0x6d => (
            [
                "sget",
                "sget-wide",
                "sget-object",
                "sget-boolean",
                "sget-byte",
                "sget-char",
                "sget-short",
                "sput",
                "sput-wide",
                "sput-object",
                "sput-boolean",
                "sput-byte",
                "sput-char",
                "sput-short",
            ][usize::from(op - 0x60)],
            2,
            3,
        ),
        0x6e..=0x72 => (
            [
                "invoke-virtual",
                "invoke-super",
                "invoke-direct",
                "invoke-static",
                "invoke-interface",
            ][usize::from(op - 0x6e)],
            3,
            4,
        ),
        0x74..=0x78 => (
            [
                "invoke-virtual/range",
                "invoke-super/range",
                "invoke-direct/range",
                "invoke-static/range",
                "invoke-interface/range",
            ][usize::from(op - 0x74)],
            3,
            4,
        ),
        0x7b..=0x8f => ("unop", 1, 0),
        0x90..=0xaf => ("binop", 2, 0),
        0xb0..=0xcf => ("binop/2addr", 1, 0),
        0xd0..=0xd7 => ("binop/lit16", 2, 0),
        0xd8..=0xe2 => ("binop/lit8", 2, 0),
        0xfa => ("invoke-polymorphic", 4, 4),
        0xfb => ("invoke-polymorphic/range", 4, 4),
        0xfc => ("invoke-custom", 3, 5),
        0xfd => ("invoke-custom/range", 3, 5),
        0xfe => ("const-method-handle", 2, 5),
        0xff => ("const-method-type", 2, 5),
        _ => ("unused", 1, 0),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Insn {
    pub offset: usize,
    pub op: String,
    pub args: String,
}

#[derive(Default)]
pub struct Refs {
    pub calls: Vec<u32>,
    pub strings: Vec<u32>,
    pub types: Vec<u32>,
    pub fields: Vec<u32>,
}

/// Recorre las instrucciones de un método (unidades u16).
pub fn walk(code: &[u8], mut f: impl FnMut(usize, u8, &[u16])) -> bool {
    let units: Vec<u16> = code
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let mut pc = 0usize;
    while pc < units.len() {
        let u0 = units[pc];
        let op = (u0 & 0xff) as u8;
        // pseudo-instrucciones de datos
        if op == 0 && u0 != 0 {
            let len = match u0 {
                0x0100 => units.get(pc + 1).map(|&n| usize::from(n) * 2 + 4),
                0x0200 => units.get(pc + 1).map(|&n| usize::from(n) * 4 + 2),
                0x0300 => {
                    let w = usize::from(*units.get(pc + 1).unwrap_or(&0));
                    let n = units
                        .get(pc + 2..pc + 4)
                        .map(|x| usize::from(x[0]) | (usize::from(x[1]) << 16));
                    n.map(|n| (n * w).div_ceil(2) + 4)
                }
                _ => Some(1),
            };
            let Some(len) = len else { return false };
            pc += len.max(1);
            continue;
        }
        let (_, len, _) = op_info(op);
        let Some(ins) = units.get(pc..pc + len) else {
            return false;
        };
        f(pc, op, ins);
        pc += len;
    }
    true
}

pub fn refs(code: &[u8]) -> (Refs, bool) {
    let mut r = Refs::default();
    let ok = walk(code, |_, op, u| {
        let (_, _, k) = op_info(op);
        let idx = match op {
            0x1b => u32::from(u[1]) | (u32::from(u[2]) << 16),
            _ => u32::from(*u.get(1).unwrap_or(&0)),
        };
        match k {
            1 => r.strings.push(idx),
            2 => r.types.push(idx),
            3 => r.fields.push(idx),
            4 => r.calls.push(idx),
            _ => {}
        }
    });
    (r, ok)
}

/// Desensamblado legible (estilo smali simplificado).
pub fn disasm(d: &Dex<'_>, code: &[u8], max: usize) -> (Vec<Insn>, bool) {
    let mut out = Vec::new();
    let mut full = true;
    let ok = walk(code, |pc, op, u| {
        if out.len() >= max {
            full = false;
            return;
        }
        let (name, _, k) = op_info(op);
        let a8 = u[0] >> 8;
        let (a4, b4) = (a8 & 0xf, a8 >> 4);
        let regs35 = |u: &[u16]| -> String {
            let n = usize::from(u[0] >> 12);
            let c = u.get(2).copied().unwrap_or(0);
            let mut v: Vec<String> = (0..n.min(4))
                .map(|i| format!("v{}", (c >> (4 * i)) & 0xf))
                .collect();
            if n == 5 {
                v.push(format!("v{}", (u[0] >> 8) & 0xf));
            }
            format!("{{{}}}", v.join(", "))
        };
        let rr = |u: &[u16]| -> String {
            let n = u[0] >> 8;
            let c = u.get(2).copied().unwrap_or(0);
            if n == 0 {
                "{}".into()
            } else {
                format!("{{v{c} .. v{}}}", u32::from(c) + u32::from(n) - 1)
            }
        };
        let refname = |idx: u32| -> String {
            match k {
                1 => format!("{:?}", d.string(idx)),
                2 => d.type_desc(idx),
                3 => d.field_ref(idx),
                4 => d.method_ref(idx),
                _ => format!("@{idx}"),
            }
        };
        let args = match op {
            0x6e..=0x72 | 0x24 | 0xfa | 0xfc => {
                format!("{}, {}", regs35(u), refname(u32::from(u[1])))
            }
            0x74..=0x78 | 0x25 | 0xfb | 0xfd => format!("{}, {}", rr(u), refname(u32::from(u[1]))),
            0x1a | 0x1c | 0x1f | 0x22 | 0x60..=0x6d | 0xfe | 0xff => {
                format!("v{a8}, {}", refname(u32::from(u[1])))
            }
            0x1b => format!(
                "v{a8}, {}",
                refname(u32::from(u[1]) | (u32::from(u[2]) << 16))
            ),
            0x20 | 0x23 | 0x52..=0x5f => format!("v{a4}, v{b4}, {}", refname(u32::from(u[1]))),
            0x12 => format!("v{a4}, {}", (b4 as i16) << 12 >> 12),
            0x13 | 0x16 => format!("v{a8}, {}", u[1] as i16),
            0x14 | 0x17 => format!("v{a8}, {:#x}", u32::from(u[1]) | (u32::from(u[2]) << 16)),
            0x28 => format!("{:+}", (a8 as u8) as i8),
            0x29 => format!("{:+}", u[1] as i16),
            0x2a | 0x26 | 0x2b | 0x2c => format!(
                "v{a8}, {:+}",
                (u32::from(u[1]) | (u32::from(u[2]) << 16)) as i32
            ),
            0x32..=0x37 => format!("v{a4}, v{b4}, {:+}", u[1] as i16),
            0x38..=0x3d => format!("v{a8}, {:+}", u[1] as i16),
            0x0a..=0x11 | 0x1d | 0x1e | 0x27 => format!("v{a8}"),
            0x01 | 0x04 | 0x07 | 0x21 => format!("v{a4}, v{b4}"),
            _ => String::new(),
        };
        out.push(Insn {
            offset: pc * 2,
            op: if name == "unop" || name.starts_with("binop") {
                format!("{name}#{op:02x}")
            } else {
                name.to_string()
            },
            args,
        });
    });
    (out, ok && full)
}

pub const ACC: &[(u32, &str)] = &[
    (0x1, "public"),
    (0x2, "private"),
    (0x4, "protected"),
    (0x8, "static"),
    (0x10, "final"),
    (0x20, "synchronized"),
    (0x40, "bridge"),
    (0x80, "varargs"),
    (0x100, "native"),
    (0x200, "interface"),
    (0x400, "abstract"),
    (0x1000, "synthetic"),
    (0x4000, "enum"),
    (0x10000, "constructor"),
];

pub fn access(a: u32, is_method: bool) -> Vec<&'static str> {
    ACC.iter()
        .filter(|(b, n)| a & b != 0 && !(is_method && (*n == "interface")))
        .map(|(_, n)| *n)
        .collect()
}
