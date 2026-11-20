//! Cuerpos de método y desensamblado CIL con resolución de tokens.

use crate::meta::{Coded, Metadata};
use crate::sig;
use reva_artifacts::util::Rd;
use serde::Serialize;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    None,
    I8,
    U8,
    Br8,
    I32,
    Br32,
    I64,
    R4,
    R8,
    Tok,
    Str,
    Switch,
    U16,
}

const ONE: &[(u8, &str, Op)] = &[
    (0x00, "nop", Op::None),
    (0x01, "break", Op::None),
    (0x02, "ldarg.0", Op::None),
    (0x03, "ldarg.1", Op::None),
    (0x04, "ldarg.2", Op::None),
    (0x05, "ldarg.3", Op::None),
    (0x06, "ldloc.0", Op::None),
    (0x07, "ldloc.1", Op::None),
    (0x08, "ldloc.2", Op::None),
    (0x09, "ldloc.3", Op::None),
    (0x0a, "stloc.0", Op::None),
    (0x0b, "stloc.1", Op::None),
    (0x0c, "stloc.2", Op::None),
    (0x0d, "stloc.3", Op::None),
    (0x0e, "ldarg.s", Op::U8),
    (0x0f, "ldarga.s", Op::U8),
    (0x10, "starg.s", Op::U8),
    (0x11, "ldloc.s", Op::U8),
    (0x12, "ldloca.s", Op::U8),
    (0x13, "stloc.s", Op::U8),
    (0x14, "ldnull", Op::None),
    (0x15, "ldc.i4.m1", Op::None),
    (0x16, "ldc.i4.0", Op::None),
    (0x17, "ldc.i4.1", Op::None),
    (0x18, "ldc.i4.2", Op::None),
    (0x19, "ldc.i4.3", Op::None),
    (0x1a, "ldc.i4.4", Op::None),
    (0x1b, "ldc.i4.5", Op::None),
    (0x1c, "ldc.i4.6", Op::None),
    (0x1d, "ldc.i4.7", Op::None),
    (0x1e, "ldc.i4.8", Op::None),
    (0x1f, "ldc.i4.s", Op::I8),
    (0x20, "ldc.i4", Op::I32),
    (0x21, "ldc.i8", Op::I64),
    (0x22, "ldc.r4", Op::R4),
    (0x23, "ldc.r8", Op::R8),
    (0x25, "dup", Op::None),
    (0x26, "pop", Op::None),
    (0x27, "jmp", Op::Tok),
    (0x28, "call", Op::Tok),
    (0x29, "calli", Op::Tok),
    (0x2a, "ret", Op::None),
    (0x2b, "br.s", Op::Br8),
    (0x2c, "brfalse.s", Op::Br8),
    (0x2d, "brtrue.s", Op::Br8),
    (0x2e, "beq.s", Op::Br8),
    (0x2f, "bge.s", Op::Br8),
    (0x30, "bgt.s", Op::Br8),
    (0x31, "ble.s", Op::Br8),
    (0x32, "blt.s", Op::Br8),
    (0x33, "bne.un.s", Op::Br8),
    (0x34, "bge.un.s", Op::Br8),
    (0x35, "bgt.un.s", Op::Br8),
    (0x36, "ble.un.s", Op::Br8),
    (0x37, "blt.un.s", Op::Br8),
    (0x38, "br", Op::Br32),
    (0x39, "brfalse", Op::Br32),
    (0x3a, "brtrue", Op::Br32),
    (0x3b, "beq", Op::Br32),
    (0x3c, "bge", Op::Br32),
    (0x3d, "bgt", Op::Br32),
    (0x3e, "ble", Op::Br32),
    (0x3f, "blt", Op::Br32),
    (0x40, "bne.un", Op::Br32),
    (0x41, "bge.un", Op::Br32),
    (0x42, "bgt.un", Op::Br32),
    (0x43, "ble.un", Op::Br32),
    (0x44, "blt.un", Op::Br32),
    (0x45, "switch", Op::Switch),
    (0x46, "ldind.i1", Op::None),
    (0x47, "ldind.u1", Op::None),
    (0x48, "ldind.i2", Op::None),
    (0x49, "ldind.u2", Op::None),
    (0x4a, "ldind.i4", Op::None),
    (0x4b, "ldind.u4", Op::None),
    (0x4c, "ldind.i8", Op::None),
    (0x4d, "ldind.i", Op::None),
    (0x4e, "ldind.r4", Op::None),
    (0x4f, "ldind.r8", Op::None),
    (0x50, "ldind.ref", Op::None),
    (0x51, "stind.ref", Op::None),
    (0x52, "stind.i1", Op::None),
    (0x53, "stind.i2", Op::None),
    (0x54, "stind.i4", Op::None),
    (0x55, "stind.i8", Op::None),
    (0x56, "stind.r4", Op::None),
    (0x57, "stind.r8", Op::None),
    (0x58, "add", Op::None),
    (0x59, "sub", Op::None),
    (0x5a, "mul", Op::None),
    (0x5b, "div", Op::None),
    (0x5c, "div.un", Op::None),
    (0x5d, "rem", Op::None),
    (0x5e, "rem.un", Op::None),
    (0x5f, "and", Op::None),
    (0x60, "or", Op::None),
    (0x61, "xor", Op::None),
    (0x62, "shl", Op::None),
    (0x63, "shr", Op::None),
    (0x64, "shr.un", Op::None),
    (0x65, "neg", Op::None),
    (0x66, "not", Op::None),
    (0x67, "conv.i1", Op::None),
    (0x68, "conv.i2", Op::None),
    (0x69, "conv.i4", Op::None),
    (0x6a, "conv.i8", Op::None),
    (0x6b, "conv.r4", Op::None),
    (0x6c, "conv.r8", Op::None),
    (0x6d, "conv.u4", Op::None),
    (0x6e, "conv.u8", Op::None),
    (0x6f, "callvirt", Op::Tok),
    (0x70, "cpobj", Op::Tok),
    (0x71, "ldobj", Op::Tok),
    (0x72, "ldstr", Op::Str),
    (0x73, "newobj", Op::Tok),
    (0x74, "castclass", Op::Tok),
    (0x75, "isinst", Op::Tok),
    (0x76, "conv.r.un", Op::None),
    (0x79, "unbox", Op::Tok),
    (0x7a, "throw", Op::None),
    (0x7b, "ldfld", Op::Tok),
    (0x7c, "ldflda", Op::Tok),
    (0x7d, "stfld", Op::Tok),
    (0x7e, "ldsfld", Op::Tok),
    (0x7f, "ldsflda", Op::Tok),
    (0x80, "stsfld", Op::Tok),
    (0x81, "stobj", Op::Tok),
    (0x82, "conv.ovf.i1.un", Op::None),
    (0x83, "conv.ovf.i2.un", Op::None),
    (0x84, "conv.ovf.i4.un", Op::None),
    (0x85, "conv.ovf.i8.un", Op::None),
    (0x86, "conv.ovf.u1.un", Op::None),
    (0x87, "conv.ovf.u2.un", Op::None),
    (0x88, "conv.ovf.u4.un", Op::None),
    (0x89, "conv.ovf.u8.un", Op::None),
    (0x8a, "conv.ovf.i.un", Op::None),
    (0x8b, "conv.ovf.u.un", Op::None),
    (0x8c, "box", Op::Tok),
    (0x8d, "newarr", Op::Tok),
    (0x8e, "ldlen", Op::None),
    (0x8f, "ldelema", Op::Tok),
    (0x90, "ldelem.i1", Op::None),
    (0x91, "ldelem.u1", Op::None),
    (0x92, "ldelem.i2", Op::None),
    (0x93, "ldelem.u2", Op::None),
    (0x94, "ldelem.i4", Op::None),
    (0x95, "ldelem.u4", Op::None),
    (0x96, "ldelem.i8", Op::None),
    (0x97, "ldelem.i", Op::None),
    (0x98, "ldelem.r4", Op::None),
    (0x99, "ldelem.r8", Op::None),
    (0x9a, "ldelem.ref", Op::None),
    (0x9b, "stelem.i", Op::None),
    (0x9c, "stelem.i1", Op::None),
    (0x9d, "stelem.i2", Op::None),
    (0x9e, "stelem.i4", Op::None),
    (0x9f, "stelem.i8", Op::None),
    (0xa0, "stelem.r4", Op::None),
    (0xa1, "stelem.r8", Op::None),
    (0xa2, "stelem.ref", Op::None),
    (0xa3, "ldelem", Op::Tok),
    (0xa4, "stelem", Op::Tok),
    (0xa5, "unbox.any", Op::Tok),
    (0xb3, "conv.ovf.i1", Op::None),
    (0xb4, "conv.ovf.u1", Op::None),
    (0xb5, "conv.ovf.i2", Op::None),
    (0xb6, "conv.ovf.u2", Op::None),
    (0xb7, "conv.ovf.i4", Op::None),
    (0xb8, "conv.ovf.u4", Op::None),
    (0xb9, "conv.ovf.i8", Op::None),
    (0xba, "conv.ovf.u8", Op::None),
    (0xc2, "refanyval", Op::Tok),
    (0xc3, "ckfinite", Op::None),
    (0xc6, "mkrefany", Op::Tok),
    (0xd0, "ldtoken", Op::Tok),
    (0xd1, "conv.u2", Op::None),
    (0xd2, "conv.u1", Op::None),
    (0xd3, "conv.i", Op::None),
    (0xd4, "conv.ovf.i", Op::None),
    (0xd5, "conv.ovf.u", Op::None),
    (0xd6, "add.ovf", Op::None),
    (0xd7, "add.ovf.un", Op::None),
    (0xd8, "mul.ovf", Op::None),
    (0xd9, "mul.ovf.un", Op::None),
    (0xda, "sub.ovf", Op::None),
    (0xdb, "sub.ovf.un", Op::None),
    (0xdc, "endfinally", Op::None),
    (0xdd, "leave", Op::Br32),
    (0xde, "leave.s", Op::Br8),
    (0xdf, "stind.i", Op::None),
    (0xe0, "conv.u", Op::None),
];

const TWO: &[(u8, &str, Op)] = &[
    (0x00, "arglist", Op::None),
    (0x01, "ceq", Op::None),
    (0x02, "cgt", Op::None),
    (0x03, "cgt.un", Op::None),
    (0x04, "clt", Op::None),
    (0x05, "clt.un", Op::None),
    (0x06, "ldftn", Op::Tok),
    (0x07, "ldvirtftn", Op::Tok),
    (0x09, "ldarg", Op::U16),
    (0x0a, "ldarga", Op::U16),
    (0x0b, "starg", Op::U16),
    (0x0c, "ldloc", Op::U16),
    (0x0d, "ldloca", Op::U16),
    (0x0e, "stloc", Op::U16),
    (0x0f, "localloc", Op::None),
    (0x11, "endfilter", Op::None),
    (0x12, "unaligned.", Op::U8),
    (0x13, "volatile.", Op::None),
    (0x14, "tail.", Op::None),
    (0x15, "initobj", Op::Tok),
    (0x16, "constrained.", Op::Tok),
    (0x17, "cpblk", Op::None),
    (0x18, "initblk", Op::None),
    (0x19, "no.", Op::U8),
    (0x1a, "rethrow", Op::None),
    (0x1c, "sizeof", Op::Tok),
    (0x1d, "refanytype", Op::None),
    (0x1e, "readonly.", Op::None),
];

#[derive(Debug, Clone, Serialize)]
pub struct Ins {
    pub offset: u32,
    pub opcode: String,
    pub operand: String,
    /// Destino de llamada / referencia resuelta (si aplica).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Body {
    pub header: &'static str,
    pub max_stack: u16,
    pub code_size: u32,
    pub locals_token: Option<String>,
    pub exception_clauses: usize,
    pub instructions: Vec<Ins>,
    pub complete: bool,
}

/// Nombre de un miembro por token (MethodDef/MemberRef/MethodSpec/Field/Type…).
pub fn token_name(m: &Metadata<'_>, tok: u32) -> String {
    let t = (tok >> 24) as u8;
    let row = tok & 0x00ff_ffff;
    match t {
        0x06 => {
            let owner = crate::owner_of_method(m, row)
                .map(|o| format!("{o}::"))
                .unwrap_or_default();
            let name = m.string(m.get(0x06, row, 3));
            sig::method_sig(m, m.blob(m.get(0x06, row, 4)), &format!("{owner}{name}"))
        }
        0x0a => {
            let parent = match Coded::MemberRefParent.decode(m.get(0x0a, row, 0)) {
                Some((pt @ (0x01 | 0x02 | 0x1b), pr)) => sig::type_name(m, pt, pr),
                Some((0x1a, pr)) => format!("[{}]", m.string(m.get(0x1a, pr, 0))),
                Some((0x06, pr)) => m.string(m.get(0x06, pr, 3)),
                _ => "?".into(),
            };
            let name = m.string(m.get(0x0a, row, 1));
            let b = m.blob(m.get(0x0a, row, 2));
            if b.first() == Some(&0x06) {
                format!("{} {parent}::{name}", sig::field_type(m, b))
            } else {
                sig::method_sig(m, b, &format!("{parent}::{name}"))
            }
        }
        0x2b => {
            let base = match Coded::MethodDefOrRef.decode(m.get(0x2b, row, 0)) {
                Some((bt, br)) => token_name(m, (u32::from(bt) << 24) | br),
                None => "?".into(),
            };
            format!("{base} <inst>")
        }
        0x04 => {
            let owner = crate::owner_of_field(m, row)
                .map(|o| format!("{o}::"))
                .unwrap_or_default();
            format!(
                "{} {owner}{}",
                sig::field_type(m, m.blob(m.get(0x04, row, 2))),
                m.string(m.get(0x04, row, 1))
            )
        }
        0x01 | 0x02 | 0x1b => sig::type_name(m, t, row),
        0x11 => "<sig>".into(),
        _ => format!("<token {tok:#010x}>"),
    }
}

/// Lee y desensambla el cuerpo de un método (bytes desde su RVA).
pub fn disassemble(m: &Metadata<'_>, code: &[u8], max_ins: usize) -> Option<Body> {
    let first = *code.first()?;
    let (header, max_stack, size, locals, hdr_len, more) = if first & 3 == 2 {
        ("tiny", 8u16, u32::from(first >> 2), None, 1usize, false)
    } else if first & 3 == 3 {
        let mut r = Rd::new(code);
        let fl = r.u16le()?;
        let ms = r.u16le()?;
        let cs = r.u32le()?;
        let lt = r.u32le()?;
        (
            "fat",
            ms,
            cs,
            if lt != 0 {
                Some(format!("{lt:#010x}"))
            } else {
                None
            },
            usize::from((fl >> 12) * 4),
            fl & 0x8 != 0,
        )
    } else {
        return None;
    };
    let body = code.get(hdr_len..hdr_len + size as usize)?;
    let mut r = Rd::new(body);
    let mut out = Vec::new();
    let mut complete = true;
    while r.left() > 0 {
        if out.len() >= max_ins {
            complete = false;
            break;
        }
        let off = r.pos as u32;
        let Some(b) = r.u8() else { break };
        let entry = if b == 0xfe {
            r.u8().and_then(|x| TWO.iter().find(|e| e.0 == x))
        } else {
            ONE.iter().find(|e| e.0 == b)
        };
        let Some(&(_, name, op)) = entry else {
            out.push(Ins {
                offset: off,
                opcode: format!(".byte {b:#04x}"),
                operand: String::new(),
                target: None,
                token: None,
            });
            complete = false;
            break;
        };
        let mut target = None;
        let mut token = None;
        let operand = match op {
            Op::None => String::new(),
            Op::I8 => r.u8().map(|x| (x as i8).to_string())?,
            Op::U8 => r.u8()?.to_string(),
            Op::U16 => r.u16le()?.to_string(),
            Op::Br8 => {
                let d = r.u8()? as i8;
                format!("IL_{:04x}", (r.pos as i64 + i64::from(d)) as u32)
            }
            Op::Br32 => {
                let d = r.i32le()?;
                format!("IL_{:04x}", (r.pos as i64 + i64::from(d)) as u32)
            }
            Op::I32 => r.i32le()?.to_string(),
            Op::I64 => (r.u64le()? as i64).to_string(),
            Op::R4 => f32::from_bits(r.u32le()?).to_string(),
            Op::R8 => f64::from_bits(r.u64le()?).to_string(),
            Op::Tok => {
                let t = r.u32le()?;
                token = Some(format!("{t:#010x}"));
                let n = token_name(m, t);
                target = Some(n.clone());
                n
            }
            Op::Str => {
                let t = r.u32le()?;
                token = Some(format!("{t:#010x}"));
                let s = m.user_string(t & 0x00ff_ffff).unwrap_or_default();
                let s = s.strip_suffix('\0').unwrap_or(&s).to_string();
                target = Some(s.clone());
                format!("{s:?}")
            }
            Op::Switch => {
                let n = r.u32le()?;
                let base = r.pos as i64 + 4 * i64::from(n);
                let ts: Vec<String> = (0..n.min(4096))
                    .filter_map(|_| r.i32le())
                    .map(|d| format!("IL_{:04x}", (base + i64::from(d)) as u32))
                    .collect();
                format!("({})", ts.join(", "))
            }
        };
        out.push(Ins {
            offset: off,
            opcode: name.to_string(),
            operand,
            target,
            token,
        });
    }
    // Sección de excepciones (alineada a 4 tras el código).
    let mut clauses = 0;
    if more {
        let p = (hdr_len + size as usize).div_ceil(4) * 4;
        if let Some(&kind) = code.get(p) {
            if kind & 0x40 != 0 {
                let n = code
                    .get(p + 1..p + 4)
                    .map(|x| u32::from(x[0]) | (u32::from(x[1]) << 8) | (u32::from(x[2]) << 16))
                    .unwrap_or(0);
                clauses = (n.saturating_sub(4) / 24) as usize;
            } else {
                clauses = usize::from(code.get(p + 1).copied().unwrap_or(0).saturating_sub(4) / 12);
            }
        }
    }
    Some(Body {
        header,
        max_stack,
        code_size: size,
        locals_token: locals,
        exception_clauses: clauses,
        instructions: out,
        complete,
    })
}

pub fn render(b: &Body) -> String {
    let mut s = format!(
        "// {} header, maxstack {}, {} bytes{}\n",
        b.header,
        b.max_stack,
        b.code_size,
        b.locals_token
            .as_ref()
            .map(|t| format!(", locals {t}"))
            .unwrap_or_default()
    );
    for i in &b.instructions {
        if i.operand.is_empty() {
            s.push_str(&format!("IL_{:04x}: {}\n", i.offset, i.opcode));
        } else {
            s.push_str(&format!(
                "IL_{:04x}: {} {}\n",
                i.offset, i.opcode, i.operand
            ));
        }
    }
    if !b.complete {
        s.push_str("// … (truncado o bytes no válidos)\n");
    }
    s
}
