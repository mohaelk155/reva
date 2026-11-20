//! Firmas (blobs) de métodos, campos y tipos → texto estilo C#.

use crate::meta::{compressed, Coded, Metadata};
use reva_artifacts::util::Rd;

/// Nombre completo de un TypeDef/TypeRef/TypeSpec.
pub fn type_name(m: &Metadata<'_>, t: u8, row: u32) -> String {
    match t {
        0x02 => {
            let base = full(
                &m.string(m.get(0x02, row, 2)),
                &m.string(m.get(0x02, row, 1)),
            );
            // NestedClass: (anidado, contenedor)
            let enclosing = (1..=m.rows(0x29))
                .find(|&r| m.get(0x29, r, 0) == row)
                .map(|r| m.get(0x29, r, 1));
            match enclosing {
                Some(e) if e != row && e != 0 => format!("{}/{}", type_name_depth(m, e, 1), base),
                _ => base,
            }
        }
        0x01 => {
            let base = full(
                &m.string(m.get(0x01, row, 2)),
                &m.string(m.get(0x01, row, 1)),
            );
            // Tipos anidados: ResolutionScope = TypeRef
            match Coded::ResolutionScope.decode(m.get(0x01, row, 0)) {
                Some((0x01, outer)) if outer != row && outer != 0 => {
                    format!("{}/{}", type_name(m, 0x01, outer), base)
                }
                _ => base,
            }
        }
        0x1b => {
            let b = m.blob(m.get(0x1b, row, 0));
            let mut r = Rd::new(b);
            ty(m, &mut r, 0)
        }
        _ => "?".into(),
    }
}

fn type_name_depth(m: &Metadata<'_>, row: u32, depth: usize) -> String {
    let base = full(
        &m.string(m.get(0x02, row, 2)),
        &m.string(m.get(0x02, row, 1)),
    );
    if depth > 8 {
        return base;
    }
    match (1..=m.rows(0x29))
        .find(|&r| m.get(0x29, r, 0) == row)
        .map(|r| m.get(0x29, r, 1))
    {
        Some(e) if e != row && e != 0 => format!("{}/{}", type_name_depth(m, e, depth + 1), base),
        _ => base,
    }
}

fn full(ns: &str, n: &str) -> String {
    if ns.is_empty() {
        n.to_string()
    } else {
        format!("{ns}.{n}")
    }
}

pub fn coded_type(m: &Metadata<'_>, v: u32) -> String {
    match Coded::TypeDefOrRef.decode(v) {
        Some((t, row)) if row != 0 => type_name(m, t, row),
        _ => String::new(),
    }
}

fn short(n: &str) -> String {
    match n {
        "System.Void" => "void",
        "System.Boolean" => "bool",
        "System.String" => "string",
        "System.Object" => "object",
        "System.Int32" => "int",
        "System.Int64" => "long",
        "System.Byte" => "byte",
        _ => return n.to_string(),
    }
    .into()
}

/// Tipo codificado en una firma.
pub fn ty(m: &Metadata<'_>, r: &mut Rd<'_>, depth: usize) -> String {
    if depth > 24 {
        return "…".into();
    }
    let Some(e) = r.u8() else { return "?".into() };
    match e {
        0x01 => "void".into(),
        0x02 => "bool".into(),
        0x03 => "char".into(),
        0x04 => "sbyte".into(),
        0x05 => "byte".into(),
        0x06 => "short".into(),
        0x07 => "ushort".into(),
        0x08 => "int".into(),
        0x09 => "uint".into(),
        0x0a => "long".into(),
        0x0b => "ulong".into(),
        0x0c => "float".into(),
        0x0d => "double".into(),
        0x0e => "string".into(),
        0x0f => format!("{}*", ty(m, r, depth + 1)),
        0x10 => format!("ref {}", ty(m, r, depth + 1)),
        0x11 | 0x12 => compressed(r)
            .map(|v| short(&coded_type(m, v)))
            .unwrap_or_else(|| "?".into()),
        0x13 => format!("!{}", compressed(r).unwrap_or(0)),
        0x1e => format!("!!{}", compressed(r).unwrap_or(0)),
        0x14 => {
            let t = ty(m, r, depth + 1);
            let rank = compressed(r).unwrap_or(1);
            let ns = compressed(r).unwrap_or(0);
            for _ in 0..ns.min(32) {
                compressed(r);
            }
            let nl = compressed(r).unwrap_or(0);
            for _ in 0..nl.min(32) {
                compressed(r);
            }
            format!("{t}[{}]", ",".repeat(rank.saturating_sub(1) as usize))
        }
        0x15 => {
            let base = ty(m, r, depth + 1);
            let n = compressed(r).unwrap_or(0);
            let args: Vec<String> = (0..n.min(32)).map(|_| ty(m, r, depth + 1)).collect();
            let base = base.split('`').next().unwrap_or("").to_string();
            format!("{base}<{}>", args.join(", "))
        }
        0x16 => "TypedReference".into(),
        0x18 => "nint".into(),
        0x19 => "nuint".into(),
        0x1b => {
            let s = method_sig(m, r.b.get(r.pos..).unwrap_or(&[]), "");
            r.pos = r.b.len();
            format!("delegate*<{s}>")
        }
        0x1c => "object".into(),
        0x1d => format!("{}[]", ty(m, r, depth + 1)),
        0x1f | 0x20 => {
            let _ = compressed(r);
            ty(m, r, depth + 1)
        }
        0x41 => "...".into(),
        0x45 => format!("pinned {}", ty(m, r, depth + 1)),
        _ => format!("<{e:#x}>"),
    }
}

/// Firma de método: "ret name(params)".
pub fn method_sig(m: &Metadata<'_>, b: &[u8], name: &str) -> String {
    let mut r = Rd::new(b);
    let Some(cc) = r.u8() else {
        return format!("? {name}()");
    };
    if cc & 0x10 != 0 {
        compressed(&mut r);
    }
    let n = compressed(&mut r).unwrap_or(0);
    let ret = ty(m, &mut r, 0);
    let ps: Vec<String> = (0..n.min(64)).map(|_| ty(m, &mut r, 0)).collect();
    let st = if cc & 0x20 == 0 && !name.is_empty() {
        "static "
    } else {
        ""
    };
    let vararg = if cc & 0x0f == 5 { ", __arglist" } else { "" };
    format!("{st}{ret} {name}({}{vararg})", ps.join(", "))
}

/// Número de parámetros declarados en una firma de método.
pub fn param_count(b: &[u8]) -> u32 {
    let mut r = Rd::new(b);
    let Some(cc) = r.u8() else { return 0 };
    if cc & 0x10 != 0 {
        compressed(&mut r);
    }
    compressed(&mut r).unwrap_or(0)
}

/// Tipo de un campo (firma 0x06 …).
pub fn field_type(m: &Metadata<'_>, b: &[u8]) -> String {
    let mut r = Rd::new(b);
    if r.u8() != Some(0x06) {
        return "?".into();
    }
    ty(m, &mut r, 0)
}

/// Argumentos fijos de un CustomAttribute cuyos parámetros son todos string.
pub fn attr_strings(b: &[u8]) -> Vec<String> {
    let mut r = Rd::new(b);
    if r.u16le() != Some(1) {
        return vec![];
    }
    let mut v = Vec::new();
    while r.left() > 2 && v.len() < 8 {
        if r.b.get(r.pos) == Some(&0xff) {
            r.pos += 1;
            v.push(String::new());
            continue;
        }
        let Some(n) = compressed(&mut r) else { break };
        let Some(s) = r.bytes(n as usize) else { break };
        match std::str::from_utf8(s) {
            Ok(x) if !x.is_empty() && !x.bytes().any(|c| c < 0x09) => v.push(x.to_string()),
            _ => break,
        }
    }
    v
}
