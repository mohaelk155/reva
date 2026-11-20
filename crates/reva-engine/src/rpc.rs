//! API de consulta del binario abierto: un único punto de entrada
//! `call(session, método, parámetros) -> JSON` que usan la consola Python, el
//! CLI y (más adelante) un servidor MCP. Las direcciones son enteros en JSON.

use crate::session::Session;
use reva_analysis::listing::{function_lines, line, Line};
use reva_analysis::{Function, XrefKind};
use reva_core::Va;
use reva_macho::commands::Segment;
use serde_json::{json, Map, Value};

pub type R<T> = Result<T, String>;

/// ¿El método modifica la sesión? (La GUI refresca las vistas después.)
pub fn is_mutation(method: &str) -> bool {
    matches!(method, "set_name" | "set_cmt")
}

fn p_u64(p: &Value, k: &str) -> R<u64> {
    match p.get(k) {
        Some(Value::Number(n)) => n.as_u64().ok_or_else(|| format!("{k}: dirección inválida")),
        Some(Value::String(s)) => {
            let t = s.trim();
            let h = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"));
            match h {
                Some(h) => u64::from_str_radix(h, 16),
                None => t.parse::<u64>(),
            }
            .map_err(|_| format!("{k}: dirección inválida: {s}"))
        }
        _ => Err(format!("falta el parámetro '{k}'")),
    }
}

fn p_opt_u64(p: &Value, k: &str) -> R<Option<u64>> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        _ => p_u64(p, k).map(Some),
    }
}

fn p_str<'v>(p: &'v Value, k: &str) -> R<&'v str> {
    p.get(k)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("falta el parámetro '{k}' (texto)"))
}

pub fn xref_type(k: XrefKind) -> &'static str {
    match k {
        XrefKind::Call => "call",
        XrefKind::TailCall => "tailcall",
        XrefKind::Jump => "jump",
        XrefKind::CondJump => "cjump",
        XrefKind::JumpTable => "switch",
        XrefKind::ObjcMsgSend => "msgsend",
        XrefKind::Read => "read",
        XrefKind::Write => "write",
        XrefKind::AddrOf => "offset",
        XrefKind::DataPtr => "dataptr",
    }
}

fn func_json(f: &Function) -> Value {
    json!({ "start": f.start, "end": f.end, "name": f.name })
}

/// Separa operandos en el nivel superior: `x0, [x1, #8]` → `["x0", "[x1, #8]"]`.
pub fn split_operands(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn line_json(s: &Session, l: &Line) -> Value {
    let mut m = Map::new();
    m.insert("ea".into(), json!(l.addr));
    m.insert(
        "size".into(),
        json!(l.bytes.as_ref().map_or(4, |b| b.len() / 2)),
    );
    m.insert("word".into(), json!(l.word));
    m.insert("mnem".into(), json!(l.mnemonic));
    m.insert("ops".into(), json!(split_operands(&l.operands)));
    let mut text = format!("{:<8} {}", l.mnemonic, l.operands)
        .trim_end()
        .to_string();
    let cmt = s
        .comments
        .get(&l.addr)
        .cloned()
        .or_else(|| l.comment.clone());
    if let Some(c) = &cmt {
        text.push_str(&format!(" ; {c}"));
    }
    m.insert("text".into(), json!(text));
    if let Some(c) = cmt {
        m.insert("comment".into(), json!(c));
    }
    if let Some(t) = l.target {
        m.insert("target".into(), json!(t));
    }
    if let Some(lb) = &l.label {
        m.insert("label".into(), json!(lb));
    }
    Value::Object(m)
}

fn is_code(s: &Session, ea: Va) -> bool {
    s.p()
        .img
        .section_containing(ea)
        .is_some_and(|sec| sec.has_code())
}

/// Nombre de una dirección (función, símbolo, nombre de análisis o renombre).
pub fn name_at(s: &Session, ea: Va) -> Option<String> {
    let p = s.p();
    if let Some(n) = p.an.name(ea) {
        return Some(n.to_string());
    }
    if let Some(f) = p.an.function(ea) {
        return Some(f.name.clone());
    }
    p.img
        .symbols
        .iter()
        .find(|y| y.address == ea && !y.name.is_empty())
        .map(|y| y.name.clone())
}

/// Ejecuta un método. Los de escritura necesitan `&mut Session`; ver [`call_mut`].
pub fn call(s: &Session, method: &str, p: &Value) -> R<Value> {
    let pa = s.p();
    let img = &pa.img;
    let a = &pa.an;
    Ok(match method {
        "info" => {
            let segs: Vec<&Segment> = img.segments.iter().filter(|g| g.segname != "__PAGEZERO" && g.vmsize > 0).collect();
            let min = segs.iter().map(|g| g.vmaddr).min().unwrap_or(0);
            let max = segs.iter().map(|g| g.vmaddr + g.vmsize).max().unwrap_or(0);
            json!({
                "file": s.file_name, "path": s.path.display().to_string(), "arch": img.arch(),
                "filetype": img.header.filetype.name(), "entry": img.entry, "min_ea": min, "max_ea": max,
                "ptr_size": img.ptr_size(), "functions": a.functions.len(), "strings": a.strings.len(),
                "classes": pa.objc.classes.len(), "uuid": img.uuid,
            })
        }
        "functions" => Value::Array(a.functions.iter().map(func_json).collect()),
        "func" => {
            let ea = p_u64(p, "ea")?;
            match a.function_containing(ea) {
                None => Value::Null,
                Some(f) => json!({
                    "start": f.start, "end": f.end, "name": f.name, "size": f.size(), "insns": f.insn_count,
                    "noreturn": f.noreturn, "thunk_to": f.thunk_to, "objc_method": f.objc_method,
                    "source": format!("{:?}", f.source).to_lowercase(),
                    "callees": f.callees,
                    "blocks": f.blocks.iter().map(|b| json!({"start": b.start, "end": b.end, "succs": b.succs, "kind": format!("{:?}", b.kind).to_lowercase()})).collect::<Vec<_>>(),
                }),
            }
        }
        "name" => json!(name_at(s, p_u64(p, "ea")?)),
        "demangle" => {
            let n = p_str(p, "name")?;
            json!(if p.get("short").and_then(Value::as_bool).unwrap_or(false) {
                reva_analysis::demangle::demangle_short(n)
            } else {
                reva_analysis::demangle::demangle(n)
            })
        }
        "swift" => {
            let md = &a.swift;
            let name_of = |va: Va| a.demangled.get(&va).or_else(|| a.names.get(&va)).cloned();
            json!({
                "types": md.types.iter().map(|t| json!({
                    "address": t.address,
                    "kind": t.kind.keyword(),
                    "name": t.name,
                    "full_name": t.full_name,
                    "generic": t.generic,
                    "access_function": t.access_function,
                    "superclass": t.superclass,
                    "fields": t.fields.iter().map(|f| json!({"name": f.name, "type": f.type_name, "mangled": f.mangled, "var": f.is_var})).collect::<Vec<_>>(),
                    "methods": t.methods.iter().map(|m| json!({"imp": m.imp, "kind": m.kind, "name": name_of(m.imp)})).collect::<Vec<_>>(),
                    "conformances": t.conformances,
                    "declaration": t.declaration_with(name_of),
                })).collect::<Vec<_>>(),
                "protocols": md.protocols.iter().map(|p| json!({"address": p.address, "name": p.full_name})).collect::<Vec<_>>(),
                "conformances": md.conformances.iter().map(|(t, p, w)| json!({"type": t, "protocol": p, "witness_table": w})).collect::<Vec<_>>(),
            })
        }
        "resolve" => {
            let q = p_str(p, "name")?;
            json!(a.resolve(q).or_else(|| img.symbols.iter().find(|y| y.name == q && y.address != 0).map(|y| y.address)))
        }
        "names" => Value::Array({
            let mut v: Vec<(Va, String)> = a.functions.iter().map(|f| (f.start, f.name.clone())).collect();
            v.extend(a.names.iter().map(|(k, n)| (*k, n.clone())));
            v.sort();
            v.dedup_by_key(|x| x.0);
            v.into_iter().map(|(ea, n)| json!([ea, n])).collect()
        }),
        "cmt" => {
            let ea = p_u64(p, "ea")?;
            json!(s.comments.get(&ea))
        }
        "read" => {
            let ea = p_u64(p, "ea")?;
            let n = p_u64(p, "size")?.min(16 << 20);
            match img.read_bytes(ea, n) {
                Some(b) => json!(b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
                None => Value::Null,
            }
        }
        "insn" => {
            let raw = p_u64(p, "ea")?;
            if matches!(img.arch(), reva_core::Arch::X86 | reva_core::Arch::X86_64) {
                if !is_code(s, raw) {
                    return Ok(Value::Null);
                }
                return Ok(reva_analysis::listing::x86_line(img, a, a.function_containing(raw), raw)
                    .map_or(Value::Null, |(l, _)| line_json(s, &l)));
            }
            let ea = raw & !3;
            if !is_code(s, ea) {
                return Ok(Value::Null);
            }
            let Some(w) = img.read_u32(ea) else { return Ok(Value::Null) };
            let l = line(img, a, a.function_containing(ea), ea, w);
            line_json(s, &l)
        }
        "disasm" => {
            let ea = p_u64(p, "ea")?;
            let f = a.function_containing(ea).ok_or_else(|| format!("{ea:#x} no está dentro de ninguna función"))?;
            Value::Array(function_lines(img, a, f).iter().map(|l| line_json(s, l)).collect())
        }
        "heads" => {
            let start = p_u64(p, "start")?;
            let end = p_u64(p, "end")?;
            let mut out = Vec::new();
            for sec in img.sections().filter(|x| x.has_code()) {
                let (lo, hi) = (start.max(sec.addr), end.min(sec.addr + sec.size));
                if matches!(img.arch(), reva_core::Arch::X86 | reva_core::Arch::X86_64) {
                    let mut ea = lo;
                    while ea < hi && out.len() < 5_000_000 {
                        out.push(ea);
                        ea += reva_analysis::x86::insn_at(img, ea).map_or(1, |i| u64::from(i.len.max(1)));
                    }
                    continue;
                }
                let mut ea = (lo + 3) & !3;
                while ea < hi && out.len() < 5_000_000 {
                    out.push(ea);
                    ea += 4;
                }
            }
            for st in a.strings.iter().filter(|x| x.address >= start && x.address < end) {
                out.push(st.address);
            }
            out.sort_unstable();
            out.dedup();
            json!(out)
        }
        "xrefs_to" | "xrefs_from" => {
            let ea = p_u64(p, "ea")?;
            let xs = if method == "xrefs_to" { a.xrefs_to(ea) } else { a.xrefs_from(ea) };
            let mut v: Vec<Value> = xs.iter().map(|x| json!({"frm": x.from, "to": x.to, "type": xref_type(x.kind), "code": x.kind.is_code()})).collect();
            if method == "xrefs_to" {
                if let Some(st) = a.string_at(ea) {
                    for x in a.string_xrefs(st) {
                        if x.to != ea {
                            v.push(json!({"frm": x.from, "to": ea, "type": xref_type(x.kind), "code": false}));
                        }
                    }
                }
            }
            Value::Array(v)
        }
        "strings" => Value::Array(
            a.strings
                .iter()
                .filter(|x| !a.is_cfstring_backing(x))
                .map(|x| {
                    json!({"ea": x.address, "value": x.value, "length": x.value.len(), "kind": format!("{:?}", x.kind).to_lowercase(),
                           "category": format!("{:?}", x.category).to_lowercase(), "section": x.section})
                })
                .collect(),
        ),
        "segments" => Value::Array(
            img.segments
                .iter()
                .flat_map(|g| {
                    g.sections.iter().map(move |x| {
                        json!({"name": x.sectname, "segment": g.segname, "start": x.addr, "end": x.addr + x.size,
                               "perm": Segment::prot_string(g.initprot), "code": x.has_code(), "zerofill": x.is_zerofill()})
                    })
                })
                .collect(),
        ),
        "classes" => {
            let o = &pa.objc;
            let meth = |kind: &str, m: &reva_macho::objc::ObjcMethod| json!({"kind": kind, "name": m.name, "types": m.types, "imp": m.imp});
            let mut v: Vec<Value> = o
                .classes
                .iter()
                .map(|k| {
                    let ms: Vec<Value> = k.class_methods.iter().map(|m| meth("+", m)).chain(k.instance_methods.iter().map(|m| meth("-", m))).collect();
                    json!({"name": k.name, "ea": k.address, "superclass": k.superclass, "category": Value::Null,
                           "ivars": k.ivars.iter().map(|i| json!({"name": i.name, "type": i.type_encoding, "offset": i.offset})).collect::<Vec<_>>(),
                           "protocols": k.protocols, "methods": ms})
                })
                .collect();
            v.extend(o.categories.iter().map(|k| {
                let ms: Vec<Value> = k.class_methods.iter().map(|m| meth("+", m)).chain(k.instance_methods.iter().map(|m| meth("-", m))).collect();
                json!({"name": k.class_name, "ea": k.address, "superclass": Value::Null, "category": k.name, "ivars": [], "protocols": k.protocols, "methods": ms})
            }));
            Value::Array(v)
        }
        "imports" => Value::Array(
            a.stubs
                .iter()
                .map(|st| json!({"ea": st.address, "name": st.name, "selector": st.selector, "got": st.got}))
                .collect(),
        ),
        "exports" => Value::Array(img.exports.iter().map(|e| json!({"name": e.name, "ea": e.address})).collect()),
        "entries" => {
            let mut v = Vec::new();
            if let Some(e) = img.entry {
                v.push(json!({"name": name_at(s, e).unwrap_or_else(|| "start".into()), "ea": e, "ordinal": e}));
            }
            v.extend(img.exports.iter().filter_map(|e| e.address.map(|ea| json!({"name": e.name, "ea": ea, "ordinal": ea}))));
            Value::Array(v)
        }
        "describe" => json!(a.describe(p_u64(p, "ea")?)),
        "segment_at" => {
            let ea = p_u64(p, "ea")?;
            match img.section_containing(ea) {
                Some(x) => json!({"name": x.sectname, "segment": x.segname, "start": x.addr, "end": x.addr + x.size, "code": x.has_code()}),
                None => Value::Null,
            }
        }
        "string_at" => {
            let ea = p_u64(p, "ea")?;
            match a.string_at(ea) {
                Some(x) => json!(x.value),
                None => {
                    // Lectura C hasta NUL (máx. 64 KiB) como IDA get_strlit_contents.
                    let max = p_opt_u64(p, "max")?.unwrap_or(65536);
                    let mut out = Vec::new();
                    let mut cur = ea;
                    while (out.len() as u64) < max {
                        match img.read_bytes(cur, 1).and_then(|b| b.first().copied()) {
                            Some(0) | None => break,
                            Some(c) => out.push(c),
                        }
                        cur += 1;
                    }
                    if out.is_empty() {
                        Value::Null
                    } else {
                        json!(String::from_utf8_lossy(&out))
                    }
                }
            }
        }
        "search" => {
            let q = p_str(p, "query")?.to_lowercase();
            let limit = p_opt_u64(p, "limit")?.unwrap_or(100) as usize;
            Value::Array(
                s.search
                    .iter()
                    .filter(|e| e.key.contains(&q))
                    .take(limit)
                    .map(|e| json!({"kind": e.kind, "ea": e.address, "label": e.label, "detail": e.detail}))
                    .collect(),
            )
        }
        "find_bytes" => {
            let pat = parse_pattern(p_str(p, "pattern")?)?;
            let limit = p_opt_u64(p, "limit")?.unwrap_or(1000) as usize;
            let mut out = Vec::new();
            for sec in img.sections().filter(|x| !x.is_zerofill()) {
                let Some(b) = img.read_bytes(sec.addr, img.readable_len(sec.addr, sec.size)) else { continue };
                let n = pat.len();
                if n == 0 || b.len() < n {
                    continue;
                }
                for i in 0..=(b.len() - n) {
                    if pat.iter().enumerate().all(|(j, m)| m.is_none_or(|v| b.get(i + j) == Some(&v))) {
                        out.push(sec.addr + i as u64);
                        if out.len() >= limit {
                            return Ok(json!(out));
                        }
                    }
                }
            }
            json!(out)
        }
        "msgsend" => {
            let ea = p_u64(p, "ea")?;
            match a.msgsend_at(ea) {
                Some(m) => serde_json::to_value(m).map_err(|e| e.to_string())?,
                None => Value::Null,
            }
        }
        "audit" => {
            let r = reva_audit::run(img, &pa.objc, a, &s.file_name, &|_| {});
            serde_json::to_value(&r).map_err(|e| e.to_string())?
        }
        "decompile" => {
            let ea = p_u64(p, "ea")?;
            let d = reva_decomp::decompile(img, a, ea)?;
            serde_json::to_value(&d).map_err(|e| e.to_string())?
        }
        "emulate" => {
            let ea = p_u64(p, "ea")?;
            let f = a.function_containing(ea).ok_or_else(|| format!("{ea:#x} no es una función"))?;
            let args = parse_emu_args(p.get("args"))?;
            let opt = emu_opts(p)?;
            serde_json::to_value(reva_emu::emulate(img, a, f.start, &args, &opt)).map_err(|e| e.to_string())?
        }
        "emulate_call" => {
            let site = p_u64(p, "ea")?;
            let opt = emu_opts(p)?;
            let r = reva_emu::emulate_call_site(img, a, site, &opt).ok_or_else(|| format!("no se pudo llegar a {site:#x} desde el inicio de su función"))?;
            serde_json::to_value(r).map_err(|e| e.to_string())?
        }
        "set_name" | "set_cmt" => return Err(format!("{method} necesita acceso de escritura")),
        other => return Err(format!("método desconocido: {other}")),
    })
}

/// Como [`call`] pero admite los métodos que modifican la sesión.
pub fn call_mut(s: &mut Session, method: &str, p: &Value) -> R<Value> {
    match method {
        "set_name" => {
            let ea = p_u64(p, "ea")?;
            let name = p_str(p, "name")?;
            if !name.is_empty()
                && !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_$.:@[]-+ ".contains(c))
            {
                return Err(format!("nombre inválido: {name}"));
            }
            s.rename(ea, name);
            Ok(json!(true))
        }
        "set_cmt" => {
            let ea = p_u64(p, "ea")?;
            let text = p_str(p, "text")?;
            s.set_comment(ea, text);
            Ok(json!(true))
        }
        _ => call(s, method, p),
    }
}

fn emu_opts(p: &Value) -> R<reva_emu::Options> {
    let mut o = reva_emu::Options::default();
    if let Some(n) = p_opt_u64(p, "max_steps")? {
        o.max_steps = n.clamp(1, 200_000_000);
    }
    if let Some(Value::Bool(b)) = p.get("follow_calls") {
        o.follow_calls = *b;
    }
    Ok(o)
}

/// Argumentos de emulación: números o texto (`"…"`, `hex:…`, `buf:N`, `0x…`).
pub fn parse_emu_args(v: Option<&Value>) -> R<Vec<reva_emu::Arg>> {
    let Some(Value::Array(items)) = v else {
        return Ok(vec![]);
    };
    items
        .iter()
        .map(|x| match x {
            Value::Number(n) => n
                .as_u64()
                .or_else(|| n.as_i64().map(|i| i as u64))
                .map(reva_emu::Arg::Int)
                .ok_or_else(|| format!("número inválido: {n}")),
            Value::String(s) => reva_emu::Arg::parse(s),
            Value::Bool(b) => Ok(reva_emu::Arg::Int(u64::from(*b))),
            other => Err(format!("argumento no válido: {other}")),
        })
        .collect()
}

/// `"de ad ?? be"` → bytes con comodines.
pub fn parse_pattern(s: &str) -> R<Vec<Option<u8>>> {
    s.split_whitespace()
        .map(|t| {
            if t == "?" || t == "??" {
                Ok(None)
            } else {
                u8::from_str_radix(t, 16)
                    .map(Some)
                    .map_err(|_| format!("byte inválido en el patrón: {t}"))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operands_split_at_top_level() {
        assert_eq!(split_operands("x0, [x1, #0x8]"), vec!["x0", "[x1, #0x8]"]);
        assert_eq!(
            split_operands("{v0.16b, v1.16b}, [x0]"),
            vec!["{v0.16b, v1.16b}", "[x0]"]
        );
        assert!(split_operands("").is_empty());
    }

    #[test]
    fn patterns_with_wildcards() {
        assert_eq!(
            parse_pattern("de ?? be").unwrap(),
            vec![Some(0xde), None, Some(0xbe)]
        );
        assert!(parse_pattern("zz").is_err());
    }
}
