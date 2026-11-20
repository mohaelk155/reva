//! Unidades de compilación DWARF: nombre, directorio, productor, lenguaje y dwo_name.

use crate::{Input, Report};
use goblin::Object;
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};
use std::borrow::Cow;

pub fn sniff(i: &Input) -> bool {
    crate::is_native(&i.bytes)
        && crate::util::sections(&i.bytes)
            .iter()
            .any(|(n, _, _)| n == ".debug_info" || n.ends_with(",__debug_info"))
}

fn lang(l: u16) -> &'static str {
    match l {
        0x01 => "C89",
        0x02 => "C",
        0x04 => "C++",
        0x0c => "C99",
        0x1a => "C++11",
        0x1d => "C11",
        0x21 => "C++14",
        0x2c => "C17",
        0x2b => "C++17",
        0x1c => "Rust",
        0x16 => "Go",
        0x1e => "Swift",
        0x10 => "ObjC",
        0x11 => "ObjC++",
        0x0e => "Fortran95",
        0x13 => "D",
        0x8001 => "Mips_Assembler",
        _ => "?",
    }
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let le = match Object::parse(b) {
        Ok(Object::Elf(e)) => e.little_endian,
        Ok(_) => true,
        Err(e) => return Err(format!("binario inválido: {e}")),
    };
    let secs = crate::util::sections(b);
    let get = |name: &str| -> Cow<'_, [u8]> {
        let mach = format!("__{}", name.trim_start_matches('.'));
        secs.iter()
            .find(|(n, _, _)| n == name || n.ends_with(&format!(",{mach}")))
            .and_then(|(_, off, size)| b.get(*off..off.saturating_add(*size)))
            .map(Cow::Borrowed)
            .unwrap_or(Cow::Borrowed(&[]))
    };
    let endian = if le {
        gimli::RunTimeEndian::Little
    } else {
        gimli::RunTimeEndian::Big
    };
    let load = |id: gimli::SectionId| -> Result<gimli::EndianSlice<'_, gimli::RunTimeEndian>, gimli::Error> {
        let data: &[u8] = match get(id.name()) {
            Cow::Borrowed(x) => x,
            Cow::Owned(_) => &[],
        };
        Ok(gimli::EndianSlice::new(data, endian))
    };
    let dwarf = gimli::Dwarf::load(load).map_err(|e| format!("DWARF: {e}"))?;
    let mut units: Vec<Value> = Vec::new();
    let mut r = Report::new("dwarf_units", "", Value::Null);
    let mut iter = dwarf.units();
    let mut errors = 0usize;
    loop {
        let header = match iter.next() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            Err(_) => {
                errors += 1;
                break;
            }
        };
        let off = header.offset().as_debug_info_offset().map(|o| o.0 as u64);
        let Ok(unit) = dwarf.unit(header) else {
            errors += 1;
            continue;
        };
        let mut entries = unit.entries();
        let Ok(Some((_, die))) = entries.next_dfs() else {
            continue;
        };
        let attr_str = |a: gimli::DwAt| -> Option<String> {
            let v = die.attr_value(a).ok()??;
            dwarf
                .attr_string(&unit, v)
                .ok()
                .map(|s| s.to_string_lossy().into_owned())
        };
        let language = die
            .attr_value(gimli::DW_AT_language)
            .ok()
            .flatten()
            .and_then(|v| match v {
                gimli::AttributeValue::Language(l) => Some(l.0),
                _ => None,
            });
        let dwo = attr_str(gimli::DW_AT_dwo_name).or_else(|| attr_str(gimli::DW_AT_GNU_dwo_name));
        units.push(json!({
            "offset": off,
            "version": unit.header.version(),
            "unit_type": format!("{:?}", unit.header.type_()).split('(').next().unwrap_or("").to_string(),
            "name": attr_str(gimli::DW_AT_name),
            "comp_dir": attr_str(gimli::DW_AT_comp_dir),
            "producer": attr_str(gimli::DW_AT_producer),
            "language": language.map(|l| json!({ "code": format!("{l:#x}"), "name": lang(l) })),
            "dwo_name": dwo,
        }));
        if let Some(o) = off {
            r = r.loc(
                Location::at_offset(o)
                    .path(".debug_info")
                    .fact(attr_str(gimli::DW_AT_name).unwrap_or_default()),
            );
        }
        if units.len() >= 20_000 {
            r = r.limit(
                "truncated",
                "más de 20000 unidades: se muestran las primeras",
            );
            break;
        }
    }
    if errors > 0 {
        r = r.limit(
            "parse_error",
            format!("{errors} unidades no se pudieron leer"),
        );
    }
    if units.is_empty() {
        r = r.limit(
            "no_debug_info",
            "no hay .debug_info (binario sin DWARF o con debug info separada)",
        );
    }
    r.summary = format!("{} unidades de compilación DWARF", units.len());
    r.coverage = if errors == 0 {
        Coverage::complete(units.len() as u64)
    } else {
        Coverage::unknown("errores al leer algunas unidades")
    };
    r.data = json!({ "units": units });
    Ok(r)
}
