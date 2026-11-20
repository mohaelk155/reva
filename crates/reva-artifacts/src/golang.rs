//! Binarios Go: buildinfo (versión de Go, módulo principal, dependencias con
//! hashes, ajustes de compilación) y pclntab (número de funciones).

use crate::util::{find, find_all, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

const MAGIC: &[u8] = b"\xff Go buildinf:";

pub fn sniff(i: &Input) -> bool {
    crate::is_native(&i.bytes) && find(&i.bytes, MAGIC).is_some()
}

fn varint_str(r: &mut Rd<'_>) -> Option<String> {
    let n = r.uleb()? as usize;
    Some(String::from_utf8_lossy(r.bytes(n)?).into_owned())
}

/// Lee un string Go (puntero+longitud) en un ejecutable no-inline (Go < 1.18).
fn ptr_str(b: &[u8], va: u64, ptr: usize, le: bool) -> Option<String> {
    let off = va_to_off(b, va)?;
    let mut r = Rd::at(b, off);
    let (p, n) = if ptr == 8 {
        if le {
            (r.u64le()?, r.u64le()?)
        } else {
            (r.u64be()?, r.u64be()?)
        }
    } else if le {
        (u64::from(r.u32le()?), u64::from(r.u32le()?))
    } else {
        (u64::from(r.u32be()?), u64::from(r.u32be()?))
    };
    let o = va_to_off(b, p)?;
    b.get(o..o + n as usize)
        .map(|s| String::from_utf8_lossy(s).into_owned())
}

fn va_to_off(b: &[u8], va: u64) -> Option<usize> {
    use goblin::Object;
    match Object::parse(b).ok()? {
        Object::Elf(e) => e
            .program_headers
            .iter()
            .find(|p| {
                p.p_type == goblin::elf::program_header::PT_LOAD
                    && va >= p.p_vaddr
                    && va < p.p_vaddr + p.p_filesz
            })
            .map(|p| (va - p.p_vaddr + p.p_offset) as usize),
        Object::PE(p) => {
            let rva = va.checked_sub(p.image_base)? as u32;
            p.sections
                .iter()
                .find(|s| rva >= s.virtual_address && rva < s.virtual_address + s.size_of_raw_data)
                .map(|s| (rva - s.virtual_address + s.pointer_to_raw_data) as usize)
        }
        Object::Mach(goblin::mach::Mach::Binary(m)) => m
            .segments
            .iter()
            .find(|s| va >= s.vmaddr && va < s.vmaddr + s.filesize)
            .map(|s| (va - s.vmaddr + s.fileoff) as usize),
        _ => None,
    }
}

fn parse_modinfo(s: &str) -> Value {
    // Los centinelas de 16 bytes (binarios) rodean el texto: nos quedamos con path…\n.
    let start = s.find("path\t").or_else(|| s.find("mod\t")).unwrap_or(0);
    let end = s.rfind('\n').map_or(s.len(), |e| e + 1).max(start);
    let body = &s[start..end];
    let mut main = Value::Null;
    let mut path = Value::Null;
    let mut deps: Vec<Value> = Vec::new();
    let mut settings = serde_json::Map::new();
    for line in body.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first().copied() {
            Some("path") => path = json!(f.get(1)),
            Some("mod") => main = json!({ "path": f.get(1), "version": f.get(2), "sum": f.get(3) }),
            Some("dep") => {
                deps.push(json!({ "path": f.get(1), "version": f.get(2), "sum": f.get(3) }))
            }
            Some("=>") => {
                if let Some(last) = deps.last_mut() {
                    last["replaced_by"] =
                        json!({ "path": f.get(1), "version": f.get(2), "sum": f.get(3) });
                }
            }
            Some("build") => {
                if let Some((k, v)) = f.get(1).and_then(|x| x.split_once('=')) {
                    settings.insert(k.to_string(), json!(v));
                }
            }
            _ => {}
        }
    }
    json!({ "path": path, "main": main, "deps": deps, "settings": settings })
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let p = find(b, MAGIC).ok_or("sin cabecera buildinfo de Go")?;
    let mut r = Rd::at(b, p + 14);
    let ptr = usize::from(r.u8().ok_or("buildinfo truncado")?);
    let flags = r.u8().ok_or("buildinfo truncado")?;
    let le = flags & 1 == 0;
    let mut rep = Report::new("go_binary", "", Value::Null);
    let (ver, modinfo) = if flags & 2 != 0 {
        let mut r = Rd::at(b, p + 32);
        (varint_str(&mut r), varint_str(&mut r))
    } else {
        let mut r = Rd::at(b, p + 16);
        let (a, c) = if ptr == 8 {
            (r.u64le(), r.u64le())
        } else {
            (r.u32le().map(u64::from), r.u32le().map(u64::from))
        };
        (
            a.and_then(|a| ptr_str(b, a, ptr, le)),
            c.and_then(|c| ptr_str(b, c, ptr, le)),
        )
    };
    let mi = modinfo.as_deref().map(parse_modinfo).unwrap_or(Value::Null);
    if modinfo.as_deref().is_none_or(str::is_empty) {
        rep = rep.limit("no_modinfo", "sin información de módulos (compilado fuera de un módulo o con -buildvcs=false y GOPATH)");
    }
    // pclntab: magic + pad + minLC + ptrSize, luego nfunc.
    let mut pcln = Value::Null;
    for (magic, gv) in [
        (0xffff_fff1u32, "1.20+"),
        (0xffff_fff0, "1.18-1.19"),
        (0xffff_fffa, "1.16-1.17"),
        (0xffff_fffb, "1.2-1.15"),
    ] {
        let m = magic.to_le_bytes();
        for q in find_all(b, &m, 32) {
            if b.get(q + 4..q + 6) == Some(&[0, 0])
                && matches!(b.get(q + 7), Some(4 | 8))
                && matches!(b.get(q + 6), Some(1 | 2 | 4))
            {
                let mut pr = Rd::at(b, q + 8);
                let nfunc = if b.get(q + 7) == Some(&8) {
                    pr.u64le()
                } else {
                    pr.u32le().map(u64::from)
                };
                pcln = json!({ "offset": q, "go_version_family": gv, "functions": nfunc });
                rep = rep.loc(Location::at_offset(q as u64).fact(format!("pclntab ({gv})")));
                break;
            }
        }
        if !pcln.is_null() {
            break;
        }
    }
    rep = rep.loc(Location::at_offset(p as u64).fact("buildinfo"));
    let deps = mi["deps"].as_array().map_or(0, Vec::len);
    rep.summary = format!(
        "Go {}: {} ({} dependencias)",
        ver.clone().unwrap_or_else(|| "?".into()),
        mi["main"]["path"]
            .as_str()
            .or(mi["path"].as_str())
            .unwrap_or("?"),
        deps
    );
    let cgo = mi["settings"]["CGO_ENABLED"].as_str().map(|v| v == "1");
    rep.data = json!({
        "go_version": ver, "pointer_size": ptr, "big_endian": !le, "inline_strings": flags & 2 != 0,
        "module": mi, "cgo": cgo, "pclntab": pcln,
    });
    rep.coverage = Coverage::complete(deps as u64);
    Ok(rep)
}
