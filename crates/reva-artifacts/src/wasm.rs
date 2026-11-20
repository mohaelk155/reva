//! WebAssembly: validación estructural, imports/exports en WAT exacto y
//! decodificación de funciones a texto WAT (formato plano, por instrucción).

use crate::util::Rd;
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    i.bytes.starts_with(b"\0asm")
}

fn valtype(t: u8) -> String {
    match t {
        0x7f => "i32",
        0x7e => "i64",
        0x7d => "f32",
        0x7c => "f64",
        0x7b => "v128",
        0x70 => "funcref",
        0x6f => "externref",
        0x69 => "exnref",
        _ => return format!("type{t:#x}"),
    }
    .into()
}

#[derive(Clone, Default)]
struct FuncType {
    params: Vec<String>,
    results: Vec<String>,
}

impl FuncType {
    fn wat(&self) -> String {
        let mut s = String::new();
        if !self.params.is_empty() {
            s.push_str(&format!(" (param {})", self.params.join(" ")));
        }
        if !self.results.is_empty() {
            s.push_str(&format!(" (result {})", self.results.join(" ")));
        }
        s
    }
}

fn name(r: &mut Rd<'_>) -> Option<String> {
    let n = r.uleb()? as usize;
    Some(String::from_utf8_lossy(r.bytes(n)?).into_owned())
}

fn limits(r: &mut Rd<'_>) -> Option<String> {
    let f = r.u8()?;
    let min = r.uleb()?;
    let max = if f & 1 != 0 { Some(r.uleb()?) } else { None };
    let mut s = format!("{min}");
    if let Some(m) = max {
        s.push_str(&format!(" {m}"));
    }
    if f & 2 != 0 {
        s.push_str(" shared");
    }
    if f & 4 != 0 {
        s = format!("i64 {s}");
    }
    Some(s)
}

fn wat_str(s: &str) -> String {
    let mut o = String::from("\"");
    for b in s.bytes() {
        match b {
            b'"' => o.push_str("\\\""),
            b'\\' => o.push_str("\\\\"),
            0x20..=0x7e => o.push(b as char),
            _ => o.push_str(&format!("\\{b:02x}")),
        }
    }
    o.push('"');
    o
}

/// Expresión constante (init de globals / offsets).
fn const_expr(r: &mut Rd<'_>) -> Option<String> {
    let mut parts = Vec::new();
    loop {
        let op = r.u8()?;
        match op {
            0x0b => break,
            0x41 => parts.push(format!("i32.const {}", r.sleb()? as i32)),
            0x42 => parts.push(format!("i64.const {}", r.sleb()?)),
            0x43 => parts.push(format!("f32.const {}", f32::from_bits(r.u32le()?))),
            0x44 => parts.push(format!("f64.const {}", f64::from_bits(r.u64le()?))),
            0x23 => parts.push(format!("global.get {}", r.uleb()?)),
            0xd0 => parts.push(format!("ref.null {}", valtype(r.u8()?))),
            0xd2 => parts.push(format!("ref.func {}", r.uleb()?)),
            0x6a => parts.push("i32.add".into()),
            0x6b => parts.push("i32.sub".into()),
            0x6c => parts.push("i32.mul".into()),
            0x7c => parts.push("i64.add".into()),
            0x7d => parts.push("i64.sub".into()),
            0x7e => parts.push("i64.mul".into()),
            _ => return None,
        }
        if parts.len() > 64 {
            return None;
        }
    }
    Some(parts.join(" "))
}

const OPS: &[(u8, &str, u8)] = &[
    // (opcode, nombre, inmediato) — 0: ninguno, 1: idx uleb, 2: memarg, 3: i32, 4: i64, 5: f32, 6: f64, 7: blocktype, 8: br_table, 9: call_indirect, 10: select t*, 11: reftype, 12: 2×idx
    (0x00, "unreachable", 0),
    (0x01, "nop", 0),
    (0x02, "block", 7),
    (0x03, "loop", 7),
    (0x04, "if", 7),
    (0x05, "else", 0),
    (0x06, "try", 7),
    (0x07, "catch", 1),
    (0x08, "throw", 1),
    (0x09, "rethrow", 1),
    (0x0a, "throw_ref", 0),
    (0x0b, "end", 0),
    (0x0c, "br", 1),
    (0x0d, "br_if", 1),
    (0x0e, "br_table", 8),
    (0x0f, "return", 0),
    (0x10, "call", 1),
    (0x11, "call_indirect", 9),
    (0x12, "return_call", 1),
    (0x13, "return_call_indirect", 9),
    (0x14, "call_ref", 1),
    (0x15, "return_call_ref", 1),
    (0x18, "delegate", 1),
    (0x19, "catch_all", 0),
    (0x1a, "drop", 0),
    (0x1b, "select", 0),
    (0x1c, "select", 10),
    (0x20, "local.get", 1),
    (0x21, "local.set", 1),
    (0x22, "local.tee", 1),
    (0x23, "global.get", 1),
    (0x24, "global.set", 1),
    (0x25, "table.get", 1),
    (0x26, "table.set", 1),
    (0x28, "i32.load", 2),
    (0x29, "i64.load", 2),
    (0x2a, "f32.load", 2),
    (0x2b, "f64.load", 2),
    (0x2c, "i32.load8_s", 2),
    (0x2d, "i32.load8_u", 2),
    (0x2e, "i32.load16_s", 2),
    (0x2f, "i32.load16_u", 2),
    (0x30, "i64.load8_s", 2),
    (0x31, "i64.load8_u", 2),
    (0x32, "i64.load16_s", 2),
    (0x33, "i64.load16_u", 2),
    (0x34, "i64.load32_s", 2),
    (0x35, "i64.load32_u", 2),
    (0x36, "i32.store", 2),
    (0x37, "i64.store", 2),
    (0x38, "f32.store", 2),
    (0x39, "f64.store", 2),
    (0x3a, "i32.store8", 2),
    (0x3b, "i32.store16", 2),
    (0x3c, "i64.store8", 2),
    (0x3d, "i64.store16", 2),
    (0x3e, "i64.store32", 2),
    (0x3f, "memory.size", 1),
    (0x40, "memory.grow", 1),
    (0x41, "i32.const", 3),
    (0x42, "i64.const", 4),
    (0x43, "f32.const", 5),
    (0x44, "f64.const", 6),
    (0x45, "i32.eqz", 0),
    (0x46, "i32.eq", 0),
    (0x47, "i32.ne", 0),
    (0x48, "i32.lt_s", 0),
    (0x49, "i32.lt_u", 0),
    (0x4a, "i32.gt_s", 0),
    (0x4b, "i32.gt_u", 0),
    (0x4c, "i32.le_s", 0),
    (0x4d, "i32.le_u", 0),
    (0x4e, "i32.ge_s", 0),
    (0x4f, "i32.ge_u", 0),
    (0x50, "i64.eqz", 0),
    (0x51, "i64.eq", 0),
    (0x52, "i64.ne", 0),
    (0x53, "i64.lt_s", 0),
    (0x54, "i64.lt_u", 0),
    (0x55, "i64.gt_s", 0),
    (0x56, "i64.gt_u", 0),
    (0x57, "i64.le_s", 0),
    (0x58, "i64.le_u", 0),
    (0x59, "i64.ge_s", 0),
    (0x5a, "i64.ge_u", 0),
    (0x5b, "f32.eq", 0),
    (0x5c, "f32.ne", 0),
    (0x5d, "f32.lt", 0),
    (0x5e, "f32.gt", 0),
    (0x5f, "f32.le", 0),
    (0x60, "f32.ge", 0),
    (0x61, "f64.eq", 0),
    (0x62, "f64.ne", 0),
    (0x63, "f64.lt", 0),
    (0x64, "f64.gt", 0),
    (0x65, "f64.le", 0),
    (0x66, "f64.ge", 0),
    (0x67, "i32.clz", 0),
    (0x68, "i32.ctz", 0),
    (0x69, "i32.popcnt", 0),
    (0x6a, "i32.add", 0),
    (0x6b, "i32.sub", 0),
    (0x6c, "i32.mul", 0),
    (0x6d, "i32.div_s", 0),
    (0x6e, "i32.div_u", 0),
    (0x6f, "i32.rem_s", 0),
    (0x70, "i32.rem_u", 0),
    (0x71, "i32.and", 0),
    (0x72, "i32.or", 0),
    (0x73, "i32.xor", 0),
    (0x74, "i32.shl", 0),
    (0x75, "i32.shr_s", 0),
    (0x76, "i32.shr_u", 0),
    (0x77, "i32.rotl", 0),
    (0x78, "i32.rotr", 0),
    (0x79, "i64.clz", 0),
    (0x7a, "i64.ctz", 0),
    (0x7b, "i64.popcnt", 0),
    (0x7c, "i64.add", 0),
    (0x7d, "i64.sub", 0),
    (0x7e, "i64.mul", 0),
    (0x7f, "i64.div_s", 0),
    (0x80, "i64.div_u", 0),
    (0x81, "i64.rem_s", 0),
    (0x82, "i64.rem_u", 0),
    (0x83, "i64.and", 0),
    (0x84, "i64.or", 0),
    (0x85, "i64.xor", 0),
    (0x86, "i64.shl", 0),
    (0x87, "i64.shr_s", 0),
    (0x88, "i64.shr_u", 0),
    (0x89, "i64.rotl", 0),
    (0x8a, "i64.rotr", 0),
    (0x8b, "f32.abs", 0),
    (0x8c, "f32.neg", 0),
    (0x8d, "f32.ceil", 0),
    (0x8e, "f32.floor", 0),
    (0x8f, "f32.trunc", 0),
    (0x90, "f32.nearest", 0),
    (0x91, "f32.sqrt", 0),
    (0x92, "f32.add", 0),
    (0x93, "f32.sub", 0),
    (0x94, "f32.mul", 0),
    (0x95, "f32.div", 0),
    (0x96, "f32.min", 0),
    (0x97, "f32.max", 0),
    (0x98, "f32.copysign", 0),
    (0x99, "f64.abs", 0),
    (0x9a, "f64.neg", 0),
    (0x9b, "f64.ceil", 0),
    (0x9c, "f64.floor", 0),
    (0x9d, "f64.trunc", 0),
    (0x9e, "f64.nearest", 0),
    (0x9f, "f64.sqrt", 0),
    (0xa0, "f64.add", 0),
    (0xa1, "f64.sub", 0),
    (0xa2, "f64.mul", 0),
    (0xa3, "f64.div", 0),
    (0xa4, "f64.min", 0),
    (0xa5, "f64.max", 0),
    (0xa6, "f64.copysign", 0),
    (0xa7, "i32.wrap_i64", 0),
    (0xa8, "i32.trunc_f32_s", 0),
    (0xa9, "i32.trunc_f32_u", 0),
    (0xaa, "i32.trunc_f64_s", 0),
    (0xab, "i32.trunc_f64_u", 0),
    (0xac, "i64.extend_i32_s", 0),
    (0xad, "i64.extend_i32_u", 0),
    (0xae, "i64.trunc_f32_s", 0),
    (0xaf, "i64.trunc_f32_u", 0),
    (0xb0, "i64.trunc_f64_s", 0),
    (0xb1, "i64.trunc_f64_u", 0),
    (0xb2, "f32.convert_i32_s", 0),
    (0xb3, "f32.convert_i32_u", 0),
    (0xb4, "f32.convert_i64_s", 0),
    (0xb5, "f32.convert_i64_u", 0),
    (0xb6, "f32.demote_f64", 0),
    (0xb7, "f64.convert_i32_s", 0),
    (0xb8, "f64.convert_i32_u", 0),
    (0xb9, "f64.convert_i64_s", 0),
    (0xba, "f64.convert_i64_u", 0),
    (0xbb, "f64.promote_f32", 0),
    (0xbc, "i32.reinterpret_f32", 0),
    (0xbd, "i64.reinterpret_f64", 0),
    (0xbe, "f32.reinterpret_i32", 0),
    (0xbf, "f64.reinterpret_i64", 0),
    (0xc0, "i32.extend8_s", 0),
    (0xc1, "i32.extend16_s", 0),
    (0xc2, "i64.extend8_s", 0),
    (0xc3, "i64.extend16_s", 0),
    (0xc4, "i64.extend32_s", 0),
    (0xd0, "ref.null", 11),
    (0xd1, "ref.is_null", 0),
    (0xd2, "ref.func", 1),
    (0xd3, "ref.as_non_null", 0),
    (0xd4, "br_on_null", 1),
    (0xd6, "br_on_non_null", 1),
];

const FC: &[(u32, &str, u8)] = &[
    (0, "i32.trunc_sat_f32_s", 0),
    (1, "i32.trunc_sat_f32_u", 0),
    (2, "i32.trunc_sat_f64_s", 0),
    (3, "i32.trunc_sat_f64_u", 0),
    (4, "i64.trunc_sat_f32_s", 0),
    (5, "i64.trunc_sat_f32_u", 0),
    (6, "i64.trunc_sat_f64_s", 0),
    (7, "i64.trunc_sat_f64_u", 0),
    (8, "memory.init", 12),
    (9, "data.drop", 1),
    (10, "memory.copy", 12),
    (11, "memory.fill", 1),
    (12, "table.init", 12),
    (13, "elem.drop", 1),
    (14, "table.copy", 12),
    (15, "table.grow", 1),
    (16, "table.size", 1),
    (17, "table.fill", 1),
];

fn blocktype(r: &mut Rd<'_>) -> Option<String> {
    let b = *r.b.get(r.pos)?;
    if b == 0x40 {
        r.pos += 1;
        return Some(String::new());
    }
    if matches!(b, 0x7f | 0x7e | 0x7d | 0x7c | 0x7b | 0x70 | 0x6f) {
        r.pos += 1;
        return Some(format!(" (result {})", valtype(b)));
    }
    let t = r.sleb()?;
    Some(format!(" (type {t})"))
}

/// Decodifica el cuerpo de una función a líneas WAT. Devuelve (líneas, completo).
fn decode_body(
    body: &[u8],
    fnames: &dyn Fn(u64) -> String,
    max_lines: usize,
) -> (Vec<String>, Vec<String>, bool) {
    let mut r = Rd::new(body);
    let mut locals = Vec::new();
    let Some(groups) = r.uleb() else {
        return (vec![], vec![], false);
    };
    for _ in 0..groups.min(50_000) {
        let (Some(n), Some(t)) = (r.uleb(), r.u8()) else {
            return (vec![], locals, false);
        };
        for _ in 0..n.min(50_000) {
            locals.push(valtype(t));
        }
    }
    let mut out = Vec::new();
    let mut depth = 1usize;
    while r.left() > 0 {
        if out.len() >= max_lines {
            return (out, locals, false);
        }
        let Some(op) = r.u8() else { break };
        let (name, imm): (String, u8) = match op {
            0xfc => {
                let Some(sub) = r.uleb() else { break };
                match FC.iter().find(|(c, _, _)| u64::from(*c) == sub) {
                    Some((_, n, i)) => ((*n).to_string(), *i),
                    None => return (out, locals, false),
                }
            }
            0xfd | 0xfe => {
                // SIMD / atómicos: se muestran sin decodificar completamente.
                let Some(sub) = r.uleb() else { break };
                let pfx = if op == 0xfd { "simd" } else { "atomic" };
                // Muchos llevan memarg; sin tabla completa no podemos seguir con seguridad.
                out.push(format!(
                    "{}{pfx}.op{sub:#x} ;; decodificación parcial",
                    "  ".repeat(depth)
                ));
                return (out, locals, false);
            }
            _ => match OPS.iter().find(|(c, _, _)| *c == op) {
                Some((_, n, i)) => ((*n).to_string(), *i),
                None => {
                    out.push(format!(
                        "{};; opcode desconocido {op:#04x}",
                        "  ".repeat(depth)
                    ));
                    return (out, locals, false);
                }
            },
        };
        let arg = match imm {
            0 => Some(String::new()),
            1 => r.uleb().map(|x| {
                if op == 0x10 || op == 0x12 {
                    format!(" {}", fnames(x))
                } else {
                    format!(" {x}")
                }
            }),
            2 => match (r.uleb(), r.uleb()) {
                (Some(a), Some(o)) => {
                    let mut s = String::new();
                    if o != 0 {
                        s.push_str(&format!(" offset={o}"));
                    }
                    let natural = match op {
                        0x2c | 0x2d | 0x30 | 0x31 | 0x3a | 0x3c => 0,
                        0x2e | 0x2f | 0x32 | 0x33 | 0x3b | 0x3d => 1,
                        0x29 | 0x2b | 0x37 | 0x39 => 3,
                        _ => 2,
                    };
                    if a != natural {
                        s.push_str(&format!(" align={}", 1u64 << a.min(63)));
                    }
                    Some(s)
                }
                _ => None,
            },
            3 => r.sleb().map(|x| format!(" {}", x as i32)),
            4 => r.sleb().map(|x| format!(" {x}")),
            5 => r.u32le().map(|x| format!(" {}", f32::from_bits(x))),
            6 => r.u64le().map(|x| format!(" {}", f64::from_bits(x))),
            7 => blocktype(&mut r),
            8 => (|| {
                let n = r.uleb()?;
                let mut v = Vec::new();
                for _ in 0..n.min(100_000) {
                    v.push(r.uleb()?.to_string());
                }
                v.push(r.uleb()?.to_string());
                Some(format!(" {}", v.join(" ")))
            })(),
            9 => match (r.uleb(), r.uleb()) {
                (Some(t), Some(tab)) => Some(if tab == 0 {
                    format!(" (type {t})")
                } else {
                    format!(" {tab} (type {t})")
                }),
                _ => None,
            },
            10 => (|| {
                let n = r.uleb()?;
                let mut v = Vec::new();
                for _ in 0..n.min(16) {
                    v.push(valtype(r.u8()?));
                }
                Some(format!(" (result {})", v.join(" ")))
            })(),
            11 => r
                .u8()
                .map(|t| format!(" {}", valtype(t).trim_end_matches("ref"))),
            12 => match (r.uleb(), r.uleb()) {
                (Some(a), Some(b)) => {
                    Some(if op == 0xfc && name == "memory.copy" && a == 0 && b == 0 {
                        String::new()
                    } else if name == "memory.init" && b == 0 {
                        format!(" {a}")
                    } else {
                        format!(" {a} {b}")
                    })
                }
                _ => None,
            },
            _ => None,
        };
        let Some(arg) = arg else {
            out.push(format!("{};; inmediato truncado", "  ".repeat(depth)));
            return (out, locals, false);
        };
        if matches!(op, 0x0b | 0x05 | 0x07 | 0x19 | 0x18) {
            depth = depth.saturating_sub(1);
        }
        if op == 0x0b && depth == 0 {
            // `end` final de la función
            return (out, locals, r.left() == 0);
        }
        out.push(format!("{}{name}{arg}", "  ".repeat(depth.max(1))));
        if matches!(op, 0x02 | 0x03 | 0x04 | 0x05 | 0x06 | 0x07 | 0x19) {
            depth += 1;
        }
    }
    (out, locals, false)
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    if !sniff(i) {
        return Err("no es un módulo WebAssembly (falta \\0asm)".into());
    }
    let mut r = Rd::at(b, 4);
    let version = r.u32le().ok_or("cabecera truncada")?;
    let mut rep = Report::new("wasm", "", Value::Null);
    if version != 1 {
        let layer = version >> 16;
        rep = rep.limit("component_model", format!("versión/capa {version:#x} (capa {layer}): probablemente un componente (component model); solo se analiza el formato de módulo core"));
    }
    let mut errors: Vec<String> = Vec::new();
    let mut types: Vec<FuncType> = Vec::new();
    let mut imports: Vec<Value> = Vec::new();
    let mut imported_funcs: Vec<(String, u32)> = Vec::new(); // (wat name, type)
    let mut func_types: Vec<u32> = Vec::new();
    let mut exports: Vec<Value> = Vec::new();
    let mut sections: Vec<Value> = Vec::new();
    let mut customs: Vec<Value> = Vec::new();
    let mut fnames: std::collections::HashMap<u64, String> = Default::default();
    let mut bodies: Vec<(usize, &[u8])> = Vec::new();
    let mut memories = Vec::new();
    let mut tables = Vec::new();
    let mut globals = Vec::new();
    let mut data_segments = 0u64;
    let mut start = None;
    let mut last_id = 0u8;
    let order = |id: u8| -> u8 {
        // orden canónico, con datacount (12) antes de code (10) y tag (13) tras memory
        match id {
            1 => 1,
            2 => 2,
            3 => 3,
            4 => 4,
            5 => 5,
            13 => 6,
            6 => 7,
            7 => 8,
            8 => 9,
            9 => 10,
            12 => 11,
            10 => 12,
            11 => 13,
            _ => 0,
        }
    };
    let mut imported_counts = [0u32; 5];
    while r.left() > 0 {
        let sec_off = r.pos;
        let Some(id) = r.u8() else { break };
        let Some(size) = r.uleb() else {
            errors.push(format!("tamaño de sección ilegible en {sec_off:#x}"));
            break;
        };
        let body_start = r.pos;
        let Some(body) = r.bytes(size as usize) else {
            errors.push(format!(
                "sección {id} en {sec_off:#x} excede el fichero ({size} bytes)"
            ));
            break;
        };
        let names = [
            "custom",
            "type",
            "import",
            "function",
            "table",
            "memory",
            "global",
            "export",
            "start",
            "element",
            "code",
            "data",
            "datacount",
            "tag",
        ];
        let sname = names.get(usize::from(id)).copied().unwrap_or("?");
        sections.push(json!({ "id": id, "name": sname, "offset": sec_off, "size": size }));
        if id != 0 {
            if order(id) == 0 {
                errors.push(format!("id de sección desconocido {id} en {sec_off:#x}"));
            } else if order(id) <= order(last_id) && last_id != 0 {
                errors.push(format!(
                    "sección {sname} fuera de orden o duplicada en {sec_off:#x}"
                ));
            }
            last_id = id;
        }
        let mut s = Rd::new(body);
        let ok: Option<()> = (|| {
            match id {
                0 => {
                    let n = name(&mut s)?;
                    if n == "name" {
                        while s.left() > 0 {
                            let sub = s.u8()?;
                            let len = s.uleb()? as usize;
                            let d = s.bytes(len)?;
                            if sub == 1 {
                                let mut nr = Rd::new(d);
                                let cnt = nr.uleb()?;
                                for _ in 0..cnt.min(1_000_000) {
                                    let idx = nr.uleb()?;
                                    let nm = name(&mut nr)?;
                                    fnames.insert(idx, nm);
                                }
                            }
                        }
                    }
                    customs.push(json!({ "name": n, "size": size }));
                }
                1 => {
                    let n = s.uleb()?;
                    for _ in 0..n.min(1_000_000) {
                        let form = s.u8()?;
                        if form == 0x4e || form == 0x50 || form == 0x4f {
                            return None; // GC rec/sub types: fuera de alcance
                        }
                        if form != 0x60 {
                            return None;
                        }
                        let np = s.uleb()?;
                        let params = (0..np.min(10_000))
                            .map(|_| s.u8().map(valtype))
                            .collect::<Option<Vec<_>>>()?;
                        let nr = s.uleb()?;
                        let results = (0..nr.min(10_000))
                            .map(|_| s.u8().map(valtype))
                            .collect::<Option<Vec<_>>>()?;
                        types.push(FuncType { params, results });
                    }
                }
                2 => {
                    let n = s.uleb()?;
                    for _ in 0..n.min(1_000_000) {
                        let m = name(&mut s)?;
                        let f = name(&mut s)?;
                        let k = s.u8()?;
                        let (desc, kind) = match k {
                            0 => {
                                let t = s.uleb()? as u32;
                                let idx = imported_counts[0];
                                imported_counts[0] += 1;
                                let sig =
                                    types.get(t as usize).map(FuncType::wat).unwrap_or_default();
                                imported_funcs.push((format!("${}", wat_ident(&f)), t));
                                (format!("(func (;{idx};) (type {t}){sig})"), "func")
                            }
                            1 => {
                                let et = valtype(s.u8()?);
                                let l = limits(&mut s)?;
                                imported_counts[1] += 1;
                                (
                                    format!("(table (;{};) {l} {et})", imported_counts[1] - 1),
                                    "table",
                                )
                            }
                            2 => {
                                let l = limits(&mut s)?;
                                imported_counts[2] += 1;
                                (
                                    format!("(memory (;{};) {l})", imported_counts[2] - 1),
                                    "memory",
                                )
                            }
                            3 => {
                                let t = valtype(s.u8()?);
                                let mutable = s.u8()? == 1;
                                imported_counts[3] += 1;
                                (
                                    format!(
                                        "(global (;{};) {})",
                                        imported_counts[3] - 1,
                                        if mutable { format!("(mut {t})") } else { t }
                                    ),
                                    "global",
                                )
                            }
                            4 => {
                                let _attr = s.u8()?;
                                let t = s.uleb()?;
                                imported_counts[4] += 1;
                                (
                                    format!("(tag (;{};) (type {t}))", imported_counts[4] - 1),
                                    "tag",
                                )
                            }
                            _ => return None,
                        };
                        imports.push(json!({ "module": m, "name": f, "kind": kind, "wat": format!("(import {} {} {desc})", wat_str(&m), wat_str(&f)) }));
                    }
                }
                3 => {
                    let n = s.uleb()?;
                    for _ in 0..n.min(10_000_000) {
                        func_types.push(s.uleb()? as u32);
                    }
                }
                4 => {
                    let n = s.uleb()?;
                    for _ in 0..n.min(100_000) {
                        let et = valtype(s.u8()?);
                        tables.push(format!("{} {et}", limits(&mut s)?));
                    }
                }
                5 => {
                    let n = s.uleb()?;
                    for _ in 0..n.min(100_000) {
                        memories.push(limits(&mut s)?);
                    }
                }
                6 => {
                    let n = s.uleb()?;
                    for _ in 0..n.min(1_000_000) {
                        let t = valtype(s.u8()?);
                        let m = s.u8()? == 1;
                        let init = const_expr(&mut s)?;
                        globals.push(json!({ "type": t, "mutable": m, "init": init }));
                    }
                }
                7 => {
                    let n = s.uleb()?;
                    for _ in 0..n.min(1_000_000) {
                        let nm = name(&mut s)?;
                        let k = s.u8()?;
                        let idx = s.uleb()?;
                        let kind = ["func", "table", "memory", "global", "tag"]
                            .get(usize::from(k))
                            .copied()?;
                        exports.push(json!({ "name": nm, "kind": kind, "index": idx, "wat": format!("(export {} ({kind} {idx}))", wat_str(&nm)) }));
                    }
                }
                8 => start = Some(s.uleb()?),
                10 => {
                    let n = s.uleb()?;
                    for _ in 0..n.min(10_000_000) {
                        let len = s.uleb()? as usize;
                        let off = s.pos;
                        bodies.push((body_start + off, s.bytes(len)?));
                    }
                }
                11 => data_segments = s.uleb()?,
                _ => {}
            }
            Some(())
        })();
        if ok.is_none() {
            errors.push(format!(
                "sección {sname} en {sec_off:#x} malformada o con extensiones no soportadas"
            ));
        }
    }
    if func_types.len() != bodies.len() {
        errors.push(format!(
            "número de funciones ({}) ≠ cuerpos de código ({})",
            func_types.len(),
            bodies.len()
        ));
    }
    let nimp = imported_counts[0] as u64;
    for (k, (wn, _)) in imported_funcs.iter().enumerate() {
        fnames
            .entry(k as u64)
            .or_insert_with(|| wn.trim_start_matches('$').to_string());
    }
    for e in &exports {
        if e["kind"] == "func" {
            if let (Some(ix), Some(n)) = (e["index"].as_u64(), e["name"].as_str()) {
                fnames.entry(ix).or_insert_with(|| n.to_string());
            }
        }
    }
    let fname = |ix: u64| -> String {
        fnames
            .get(&ix)
            .map(|n| format!("${}", wat_ident(n)))
            .unwrap_or_else(|| ix.to_string())
    };
    // Funciones definidas, decodificadas.
    let mut funcs = Vec::new();
    let mut complete = 0usize;
    let mut wat_text = String::from("(module\n");
    for (k, t) in types.iter().enumerate() {
        wat_text.push_str(&format!("  (type (;{k};) (func{}))\n", t.wat()));
    }
    for im in &imports {
        wat_text.push_str(&format!("  {}\n", im["wat"].as_str().unwrap_or("")));
    }
    let budget_lines = 200_000usize;
    let mut used = 0usize;
    for (k, (off, body)) in bodies.iter().enumerate() {
        let idx = nimp + k as u64;
        let ty = func_types.get(k).copied().unwrap_or(0);
        let sig = types
            .get(ty as usize)
            .map(FuncType::wat)
            .unwrap_or_default();
        let (lines, locals, ok) = if used < budget_lines {
            decode_body(body, &fname, (budget_lines - used).min(20_000))
        } else {
            (vec![], vec![], false)
        };
        used += lines.len();
        if ok {
            complete += 1;
        }
        let mut f = format!("  (func {} (;{idx};) (type {ty}){sig}\n", fname(idx));
        if !locals.is_empty() {
            f.push_str(&format!("    (local {})\n", locals.join(" ")));
        }
        for l in &lines {
            f.push_str(&format!("  {l}\n"));
        }
        if !ok {
            f.push_str("    ;; decodificación incompleta\n");
        }
        f.push_str("  )\n");
        wat_text.push_str(&f);
        funcs.push(json!({ "index": idx, "name": fnames.get(&idx), "type": ty, "signature": sig.trim(), "offset": off, "size": body.len(), "instructions": lines.len(), "decoded_completely": ok }));
        rep = rep.loc(
            Location::at_offset(*off as u64)
                .function(fname(idx))
                .fact(format!("func {idx}{sig}")),
        );
    }
    for (k, m) in memories.iter().enumerate() {
        wat_text.push_str(&format!(
            "  (memory (;{};) {m})\n",
            imported_counts[2] as usize + k
        ));
    }
    for e in &exports {
        wat_text.push_str(&format!("  {}\n", e["wat"].as_str().unwrap_or("")));
    }
    if let Some(s) = start {
        wat_text.push_str(&format!("  (start {})\n", fname(s)));
    }
    wat_text.push_str(")\n");
    let valid = errors.is_empty();
    for e in &errors {
        rep = rep.limit("validation", e.clone());
    }
    if complete < bodies.len() {
        rep = rep.limit("partial_decode", format!("{} de {} funciones no se decodificaron por completo (SIMD/atómicos/GC o límite de tamaño)", bodies.len() - complete, bodies.len()));
    }
    let lang = customs
        .iter()
        .filter_map(|c| c["name"].as_str())
        .find_map(|n| match n {
            "producers" => Some("ver sección producers"),
            n if n.starts_with(".debug") => Some("con DWARF"),
            _ => None,
        });
    rep.summary = format!(
        "módulo wasm {}: {} imports, {} exports, {} funciones ({} decodificadas)",
        if valid { "válido" } else { "con errores" },
        imports.len(),
        exports.len(),
        bodies.len(),
        complete
    );
    rep.data = json!({
        "version": version, "valid_structure": valid, "validation_errors": errors,
        "sections": sections, "custom_sections": customs, "types": types.iter().map(|t| t.wat().trim().to_string()).collect::<Vec<_>>(),
        "imports": imports, "exports": exports, "memories": memories, "tables": tables, "globals": globals,
        "data_segments": data_segments, "start": start, "functions": funcs, "producer_hint": lang,
        "wat": wat_text,
    });
    rep.coverage = Coverage::complete(bodies.len() as u64);
    Ok(rep.limit("structural_validation", "la validación es estructural (secciones, tamaños, orden, conteos); no se comprueba el tipado de la pila"))
}

fn wat_ident(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "!#$%&'*+-./:<=>?@\\^_`|~".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}
