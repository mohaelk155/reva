//! Dependencias ELF: DT_NEEDED, SONAME, RPATH/RUNPATH, versiones GNU e imports.

use crate::{Input, Report};
use goblin::elf::Elf;
use reva_core::evidence::{Coverage, Location};
use serde_json::json;

pub fn sniff(i: &Input) -> bool {
    i.bytes.starts_with(b"\x7fELF")
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let e = Elf::parse(&i.bytes).map_err(|e| format!("ELF inválido: {e}"))?;
    let needed: Vec<String> = e.libraries.iter().map(|s| s.to_string()).collect();
    let soname = e.soname.map(str::to_string);
    let rpaths: Vec<String> = e.rpaths.iter().map(|s| s.to_string()).collect();
    let runpaths: Vec<String> = e.runpaths.iter().map(|s| s.to_string()).collect();
    // Versiones requeridas (.gnu.version_r) y definidas (.gnu.version_d).
    let mut verneed = Vec::new();
    if let Some(vn) = &e.verneed {
        for need in vn.iter() {
            let file = e.dynstrtab.get_at(need.vn_file).unwrap_or("?").to_string();
            let vers: Vec<String> = need
                .iter()
                .filter_map(|a| e.dynstrtab.get_at(a.vna_name).map(str::to_string))
                .collect();
            verneed.push(json!({ "file": file, "versions": vers }));
        }
    }
    let mut verdef = Vec::new();
    if let Some(vd) = &e.verdef {
        for d in vd.iter() {
            let names: Vec<String> = d
                .iter()
                .filter_map(|a| e.dynstrtab.get_at(a.vda_name).map(str::to_string))
                .collect();
            verdef.push(json!({ "index": d.vd_ndx, "names": names }));
        }
    }
    // Imports: símbolos dinámicos indefinidos, con su versión si existe.
    let versym = e.versym.as_ref();
    let mut ver_by_index: std::collections::HashMap<u16, String> = std::collections::HashMap::new();
    if let Some(vn) = &e.verneed {
        for need in vn.iter() {
            for a in need.iter() {
                if let Some(n) = e.dynstrtab.get_at(a.vna_name) {
                    ver_by_index.insert(a.vna_other, n.to_string());
                }
            }
        }
    }
    let mut imports = Vec::new();
    let mut exports = 0usize;
    for (k, s) in e.dynsyms.iter().enumerate() {
        let Some(name) = e.dynstrtab.get_at(s.st_name) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        if s.st_shndx == 0 {
            let ver = versym
                .and_then(|v| v.get_at(k))
                .and_then(|v| ver_by_index.get(&(v.vs_val & 0x7fff)).cloned());
            imports.push(json!({ "name": name, "version": ver, "weak": s.st_bind() == goblin::elf::sym::STB_WEAK }));
        } else if s.st_bind() != goblin::elf::sym::STB_LOCAL {
            exports += 1;
        }
    }
    let interp = e.interpreter.map(str::to_string);
    let mut r = Report::new(
        "elf_dependencies",
        format!("{} librerías (DT_NEEDED), {} imports, {} exports", needed.len(), imports.len(), exports),
        json!({
            "needed": needed, "soname": soname, "interpreter": interp, "rpath": rpaths, "runpath": runpaths,
            "version_needs": verneed, "version_definitions": verdef, "imports": imports, "export_count": exports,
        }),
    )
    .cov(Coverage::complete(e.dynsyms.len() as u64));
    if e.dynamic.is_none() {
        r = r.limit(
            "static_binary",
            "sin sección .dynamic: binario estático (no hay dependencias dinámicas que listar)",
        );
    }
    for n in &needed {
        r = r.loc(Location::file(i.name.clone()).fact(format!("DT_NEEDED {n}")));
    }
    Ok(r)
}
