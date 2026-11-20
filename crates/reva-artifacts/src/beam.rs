//! Módulos Erlang/Elixir compilados (.beam): chunks IFF, átomos, exports,
//! imports, literales, atributos y versión del compilador.

use crate::util::Rd;
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    i.bytes.get(..4) == Some(b"FOR1") && i.bytes.get(8..12) == Some(b"BEAM")
}

/// Decodifica un término External Term Format sencillo (para atributos).
fn etf(r: &mut Rd<'_>, depth: usize) -> Option<Value> {
    if depth > 32 {
        return None;
    }
    let tag = r.u8()?;
    Some(match tag {
        97 => json!(r.u8()?),
        98 => json!(r.u32be()? as i32),
        100 | 118 => {
            let n = usize::from(r.u16be()?);
            json!(String::from_utf8_lossy(r.bytes(n)?))
        }
        115 | 119 => {
            let n = usize::from(r.u8()?);
            json!(String::from_utf8_lossy(r.bytes(n)?))
        }
        104 | 105 => {
            let n = if tag == 104 {
                usize::from(r.u8()?)
            } else {
                r.u32be()? as usize
            };
            let mut v = Vec::new();
            for _ in 0..n.min(10_000) {
                v.push(etf(r, depth + 1)?);
            }
            json!({ "tuple": v })
        }
        106 => json!([]),
        107 => {
            let n = usize::from(r.u16be()?);
            json!(String::from_utf8_lossy(r.bytes(n)?))
        }
        108 => {
            let n = r.u32be()? as usize;
            let mut v = Vec::new();
            for _ in 0..n.min(100_000) {
                v.push(etf(r, depth + 1)?);
            }
            let tail = etf(r, depth + 1)?;
            if tail != json!([]) {
                v.push(json!({ "tail": tail }));
            }
            json!(v)
        }
        109 => {
            let n = r.u32be()? as usize;
            json!({ "binary": String::from_utf8_lossy(r.bytes(n)?) })
        }
        110 => {
            let n = usize::from(r.u8()?);
            let sign = r.u8()?;
            let d = r.bytes(n)?;
            let mut x: i128 = 0;
            for (k, b) in d.iter().enumerate().take(15) {
                x |= i128::from(*b) << (8 * k);
            }
            json!(if sign == 1 { -x } else { x }.to_string())
        }
        116 => {
            let n = r.u32be()? as usize;
            let mut m = serde_json::Map::new();
            for _ in 0..n.min(10_000) {
                let k = etf(r, depth + 1)?;
                let v = etf(r, depth + 1)?;
                m.insert(
                    k.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| k.to_string()),
                    v,
                );
            }
            Value::Object(m)
        }
        70 => json!(f64::from_bits(r.u64be()?)),
        _ => return None,
    })
}

fn decode_etf(b: &[u8]) -> Option<Value> {
    let mut r = Rd::new(b);
    if r.u8()? != 131 {
        return None;
    }
    if b.get(1) == Some(&80) {
        // comprimido: 'P' + tamaño + zlib
        let mut r2 = Rd::at(b, 2);
        let n = r2.u32be()? as usize;
        let d = crate::util::zlib_decompress(b.get(6..)?, n.min(64 << 20))?;
        let mut r3 = Rd::new(&d);
        return etf(&mut r3, 0);
    }
    etf(&mut r, 0)
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    if !sniff(i) {
        return Err("no es un fichero BEAM (FOR1…BEAM)".into());
    }
    let mut r = Rd::at(b, 12);
    let mut chunks: Vec<(String, usize, &[u8])> = Vec::new();
    while r.left() >= 8 {
        let start = r.pos;
        let id = String::from_utf8_lossy(r.bytes(4).unwrap_or(b"????")).into_owned();
        let Some(len) = r.u32be() else { break };
        let Some(body) = r.bytes(len as usize) else {
            break;
        };
        let _ = r.skip((4 - len as usize % 4) % 4);
        chunks.push((id, start, body));
    }
    let chunk = |id: &str| chunks.iter().find(|(c, _, _)| c == id).map(|(_, _, d)| *d);
    // Átomos: AtU8 (OTP 20+) o Atom (latin1). Índices 1-based.
    let mut atoms: Vec<String> = Vec::new();
    let mut rep = Report::new("beam", "", Value::Null);
    if let Some(a) = chunk("AtU8").or_else(|| chunk("Atom")) {
        let mut ar = Rd::new(a);
        let n = ar.u32be().unwrap_or(0) as i32;
        let compact = n < 0; // OTP 28: longitud negativa → tamaños codificados compactos
        for _ in 0..n.unsigned_abs().min(1_000_000) {
            let len = if compact {
                let t = ar.u8().unwrap_or(0);
                if t & 0x08 == 0 {
                    usize::from(t >> 4)
                } else {
                    (usize::from(t & 0xe0) << 3) | usize::from(ar.u8().unwrap_or(0))
                }
            } else {
                usize::from(ar.u8().unwrap_or(0))
            };
            let Some(s) = ar.bytes(len) else { break };
            atoms.push(String::from_utf8_lossy(s).into_owned());
        }
    }
    let atom = |k: u32| {
        atoms
            .get((k as usize).wrapping_sub(1))
            .cloned()
            .unwrap_or_else(|| format!("atom#{k}"))
    };
    let module = atoms.first().cloned().unwrap_or_else(|| "?".into());
    let triples = |id: &str, with_mod: bool| -> Vec<Value> {
        let Some(d) = chunk(id) else { return vec![] };
        let mut t = Rd::new(d);
        let n = t.u32be().unwrap_or(0);
        let mut out = Vec::new();
        for _ in 0..n.min(1_000_000) {
            if with_mod {
                let (Some(m), Some(f), Some(a)) = (t.u32be(), t.u32be(), t.u32be()) else {
                    break;
                };
                out.push(json!({ "module": atom(m), "function": atom(f), "arity": a }));
            } else {
                let (Some(f), Some(a), Some(l)) = (t.u32be(), t.u32be(), t.u32be()) else {
                    break;
                };
                out.push(json!({ "function": atom(f), "arity": a, "label": l }));
            }
        }
        out
    };
    let exports = triples("ExpT", false);
    let locals = triples("LocT", false);
    let imports = triples("ImpT", true);
    let mut code = Value::Null;
    if let Some(c) = chunk("Code") {
        let mut cr = Rd::new(c);
        let (hl, fmt, maxop, labels, funcs) =
            (cr.u32be(), cr.u32be(), cr.u32be(), cr.u32be(), cr.u32be());
        code = json!({ "header_len": hl, "format": fmt, "max_opcode": maxop, "labels": labels, "functions": funcs, "bytes": c.len() });
    }
    let literals = chunk("LitT").map(|l| {
        let n = l
            .get(..4)
            .map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
            .unwrap_or(0);
        json!({ "compressed_size": l.len(), "uncompressed_size": n })
    });
    let attrs = chunk("Attr").and_then(decode_etf);
    let cinfo = chunk("CInf").and_then(decode_etf);
    let strings = chunk("StrT").map(|s| String::from_utf8_lossy(s).into_owned());
    let has_docs = chunk("Docs").is_some();
    let has_debug = chunk("Dbgi").is_some() || chunk("Abst").is_some();
    if !has_debug {
        rep = rep.limit(
            "no_abstract_code",
            "sin Dbgi/Abst: no se puede reconstruir el código fuente; solo hay bytecode BEAM",
        );
    }
    for (id, off, body) in &chunks {
        rep = rep.loc(
            Location::at_offset(*off as u64).fact(format!("chunk {id} ({} bytes)", body.len())),
        );
    }
    let elixir = module.starts_with("Elixir.");
    rep.summary = format!(
        "{} {module}: {} exports, {} imports, {} átomos",
        if elixir {
            "módulo Elixir"
        } else {
            "módulo Erlang"
        },
        exports.len(),
        imports.len(),
        atoms.len()
    );
    rep.data = json!({
        "module": module, "language": if elixir { "elixir" } else { "erlang" },
        "chunks": chunks.iter().map(|(id, off, body)| json!({ "id": id, "offset": off, "size": body.len() })).collect::<Vec<_>>(),
        "atoms": atoms, "exports": exports, "locals": locals, "imports": imports, "code": code,
        "literals": literals, "attributes": attrs, "compile_info": cinfo, "string_table": strings,
        "has_docs": has_docs, "has_debug_info": has_debug,
    });
    rep.coverage = Coverage::complete(chunks.len() as u64);
    Ok(rep)
}
