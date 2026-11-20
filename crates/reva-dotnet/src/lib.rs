//! Ensamblados .NET: metadatos ECMA-335 (ensamblado, referencias, tipos,
//! métodos, P/Invoke, recursos, atributos), CIL desensamblado con tokens
//! resueltos, dependencias nativas y bundles single-file de .NET.
// Las tablas de metadatos se indexan tras validar rangos; la robustez ante
// entradas corruptas se prueba en tests/dotnet.rs.
#![allow(clippy::indexing_slicing)]

pub mod bundle;
pub mod cil;
pub mod meta;
pub mod sig;

use meta::{Coded, Metadata, TABLE_NAMES};
use reva_artifacts::{Input, Kind, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

/// PE + metadatos listos para consultar.
pub struct Image<'a> {
    pub bytes: &'a [u8],
    pub sections: Vec<(u32, u32, u32)>, // (va, raw_size, raw_ptr)
    pub image_base: u64,
    pub clr_flags: u32,
    pub entry_token: u32,
    pub runtime: (u16, u16),
    pub resources: (u32, u32),
    pub strong_name: (u32, u32),
    pub managed_native_header: (u32, u32),
    pub vtable_fixups: (u32, u32),
    pub md: Metadata<'a>,
    pub md_offset: usize,
    pub pe_imports: Vec<String>,
}

impl<'a> Image<'a> {
    pub fn rva_to_off(&self, rva: u32) -> Option<usize> {
        self.sections
            .iter()
            .find(|(va, sz, _)| rva >= *va && rva < va.saturating_add(*sz))
            .map(|(va, _, p)| (rva - va + p) as usize)
    }
}

/// ¿PE con directorio CLR?
pub fn is_dotnet(b: &[u8]) -> bool {
    clr_dir(b).is_some_and(|(r, s)| r != 0 && s >= 0x48)
}

fn clr_dir(b: &[u8]) -> Option<(u32, u32)> {
    if !b.starts_with(b"MZ") {
        return None;
    }
    let pe = goblin::pe::PE::parse(b).ok()?;
    let d = pe
        .header
        .optional_header?
        .data_directories
        .get_clr_runtime_header()
        .copied()?;
    Some((d.virtual_address, d.size))
}

pub fn open(b: &[u8]) -> Result<Image<'_>, String> {
    let pe = goblin::pe::PE::parse(b).map_err(|e| format!("PE inválido: {e}"))?;
    let (crva, _) = clr_dir(b)
        .filter(|(r, _)| *r != 0)
        .ok_or("no es un ensamblado .NET (sin cabecera CLR)")?;
    let sections: Vec<(u32, u32, u32)> = pe
        .sections
        .iter()
        .map(|s| {
            (
                s.virtual_address,
                s.virtual_size.max(s.size_of_raw_data),
                s.pointer_to_raw_data,
            )
        })
        .collect();
    let pe_imports: Vec<String> = pe.libraries.iter().map(|s| s.to_string()).collect();
    let image_base = pe.image_base;
    let tmp = Image {
        bytes: b,
        sections,
        image_base,
        clr_flags: 0,
        entry_token: 0,
        runtime: (0, 0),
        resources: (0, 0),
        strong_name: (0, 0),
        managed_native_header: (0, 0),
        vtable_fixups: (0, 0),
        md: Metadata {
            version: String::new(),
            strings: &[],
            us: &[],
            blob: &[],
            guid: &[],
            tables: vec![],
            uncompressed: false,
            streams: vec![],
            warnings: vec![],
        },
        md_offset: 0,
        pe_imports,
    };
    let coff = tmp
        .rva_to_off(crva)
        .ok_or("cabecera CLR fuera de las secciones")?;
    let mut r = reva_artifacts::util::Rd::at(b, coff);
    let _cb = r.u32le().ok_or("cabecera CLR truncada")?;
    let runtime = (r.u16le().unwrap_or(0), r.u16le().unwrap_or(0));
    let (md_rva, md_size) = (r.u32le().unwrap_or(0), r.u32le().unwrap_or(0));
    let flags = r.u32le().unwrap_or(0);
    let entry = r.u32le().unwrap_or(0);
    let resources = (r.u32le().unwrap_or(0), r.u32le().unwrap_or(0));
    let strong_name = (r.u32le().unwrap_or(0), r.u32le().unwrap_or(0));
    let _cm = (r.u32le(), r.u32le());
    let vt = (r.u32le().unwrap_or(0), r.u32le().unwrap_or(0));
    let _eat = (r.u32le(), r.u32le());
    let mnh = (r.u32le().unwrap_or(0), r.u32le().unwrap_or(0));
    let mo = tmp
        .rva_to_off(md_rva)
        .ok_or("metadatos fuera de las secciones")?;
    let md_bytes = b
        .get(mo..mo.saturating_add(md_size as usize))
        .or_else(|| b.get(mo..))
        .ok_or("metadatos truncados")?;
    let md = Metadata::parse(md_bytes, mo)?;
    Ok(Image {
        clr_flags: flags,
        entry_token: entry,
        runtime,
        resources,
        strong_name,
        managed_native_header: mnh,
        vtable_fixups: vt,
        md,
        md_offset: mo,
        ..tmp
    })
}

/// Tipo propietario de un MethodDef (fila).
pub fn owner_of_method(m: &Metadata<'_>, row: u32) -> Option<String> {
    owner(m, row, 5, 0x06)
}

pub fn owner_of_field(m: &Metadata<'_>, row: u32) -> Option<String> {
    owner(m, row, 4, 0x04)
}

fn owner(m: &Metadata<'_>, row: u32, col: usize, child: u8) -> Option<String> {
    let n = m.rows(0x02);
    // Búsqueda binaria: las listas son crecientes.
    let (mut lo, mut hi) = (1u32, n);
    while lo <= hi && hi > 0 {
        let mid = lo + (hi - lo) / 2;
        let (s, e) = m.list_range(0x02, mid, col, child);
        if row < s {
            hi = mid - 1;
        } else if row >= e {
            lo = mid + 1;
        } else {
            return Some(sig::type_name(m, 0x02, mid));
        }
    }
    None
}

fn version(m: &Metadata<'_>, t: u8, row: u32, first: usize) -> String {
    format!(
        "{}.{}.{}.{}",
        m.get(t, row, first),
        m.get(t, row, first + 1),
        m.get(t, row, first + 2),
        m.get(t, row, first + 3)
    )
}

fn pkt(b: &[u8]) -> Option<String> {
    if b.is_empty() {
        return None;
    }
    if b.len() == 8 {
        return Some(reva_artifacts::util::hex(b));
    }
    // Clave pública completa → token = últimos 8 bytes del SHA-1, invertidos.
    let h = reva_artifacts::util::sha1(b);
    let raw: Vec<u8> = (0..20)
        .filter_map(|k| u8::from_str_radix(h.get(2 * k..2 * k + 2)?, 16).ok())
        .collect();
    let mut t: Vec<u8> = raw.get(12..20)?.to_vec();
    t.reverse();
    Some(reva_artifacts::util::hex(&t))
}

const OBFUSCATOR_ATTRS: &[(&str, &str)] = &[
    ("ConfusedByAttribute", "ConfuserEx"),
    ("DotfuscatorAttribute", "Dotfuscator"),
    ("PoweredByAttribute", "SmartAssembly"),
    ("SmartAssembly.Attributes", "SmartAssembly"),
    ("BabelObfuscatorAttribute", "Babel"),
    ("ObfuscatedByGoliath", "Goliath"),
    ("NETGuard", ".NET Guard"),
    ("Xenocode.Client.Attributes", "Xenocode"),
    ("CryptoObfuscator", "Crypto Obfuscator"),
    ("YanoAttribute", "Yano"),
    ("NineRays.Obfuscator", "Spices.Net"),
    ("ZYXDNGuarder", "DNGuard"),
    ("EMyPID_8234_", "Agile.NET"),
];

/// Resumen completo del ensamblado.
pub fn describe(img: &Image<'_>, max_methods: usize) -> (Value, Vec<String>) {
    let m = &img.md;
    let mut limits: Vec<String> = m.warnings.clone();
    let counts: serde_json::Map<String, Value> = (0..0x2du8)
        .filter(|&t| m.rows(t) > 0)
        .map(|t| (TABLE_NAMES[usize::from(t)].to_string(), json!(m.rows(t))))
        .collect();
    let asm = if m.rows(0x20) > 0 {
        json!({
            "name": m.string(m.get(0x20, 1, 7)), "version": version(m, 0x20, 1, 1), "culture": m.string(m.get(0x20, 1, 8)),
            "flags": format!("{:#x}", m.get(0x20, 1, 5)), "public_key_token": pkt(m.blob(m.get(0x20, 1, 6))), "hash_algorithm": format!("{:#x}", m.get(0x20, 1, 0)),
        })
    } else {
        Value::Null
    };
    let module = json!({ "name": m.string(m.get(0x00, 1, 1)), "mvid": m.guid(m.get(0x00, 1, 2)) });
    let refs: Vec<Value> = (1..=m.rows(0x23))
        .map(|r| json!({ "name": m.string(m.get(0x23, r, 6)), "version": version(m, 0x23, r, 0), "culture": m.string(m.get(0x23, r, 7)), "public_key_token": pkt(m.blob(m.get(0x23, r, 5))) }))
        .collect();
    let modrefs: Vec<String> = (1..=m.rows(0x1a))
        .map(|r| m.string(m.get(0x1a, r, 0)))
        .collect();
    // P/Invoke
    let mut pinv = Vec::new();
    for r in 1..=m.rows(0x1c) {
        let flags = m.get(0x1c, r, 0);
        let (ft, frow) = Coded::MemberForwarded
            .decode(m.get(0x1c, r, 1))
            .unwrap_or((0, 0));
        let method = if ft == 0x06 {
            m.string(m.get(0x06, frow, 3))
        } else {
            String::new()
        };
        let owner = if ft == 0x06 {
            owner_of_method(m, frow)
        } else {
            None
        };
        let module = m.string(m.get(0x1a, m.get(0x1c, r, 3), 0));
        let charset = match flags & 6 {
            2 => "Ansi",
            4 => "Unicode",
            6 => "Auto",
            _ => "NotSpec",
        };
        pinv.push(json!({
            "method": method, "owner": owner, "module": module, "entry_point": m.string(m.get(0x1c, r, 2)),
            "token": format!("{:#010x}", 0x0600_0000 | frow), "charset": charset, "set_last_error": flags & 0x40 != 0,
            "signature": if ft == 0x06 { sig::method_sig(m, m.blob(m.get(0x06, frow, 4)), &method) } else { String::new() },
        }));
    }
    // Atributos de ensamblado relevantes
    let mut attrs = serde_json::Map::new();
    let mut ivt = Vec::new();
    let mut obf: Vec<String> = Vec::new();
    for r in 1..=m.rows(0x0c) {
        let ty = match Coded::CustomAttributeType.decode(m.get(0x0c, r, 1)) {
            Some((0x0a, mr)) => match Coded::MemberRefParent.decode(m.get(0x0a, mr, 0)) {
                Some((t @ (0x01 | 0x02), row)) => sig::type_name(m, t, row),
                _ => String::new(),
            },
            Some((0x06, md)) => owner_of_method(m, md).unwrap_or_default(),
            _ => String::new(),
        };
        let short = ty.rsplit('.').next().unwrap_or("").to_string();
        for (needle, name) in OBFUSCATOR_ATTRS {
            if ty.contains(needle) && !obf.iter().any(|o| o == name) {
                obf.push((*name).to_string());
            }
        }
        let key = match short.as_str() {
            "TargetFrameworkAttribute" => "target_framework",
            "AssemblyCompanyAttribute" => "company",
            "AssemblyProductAttribute" => "product",
            "AssemblyTitleAttribute" => "title",
            "AssemblyInformationalVersionAttribute" => "informational_version",
            "AssemblyFileVersionAttribute" => "file_version",
            "AssemblyCopyrightAttribute" => "copyright",
            "AssemblyDescriptionAttribute" => "description",
            "AssemblyConfigurationAttribute" => "configuration",
            "InternalsVisibleToAttribute" => {
                if let Some(s) = sig::attr_strings(m.blob(m.get(0x0c, r, 2))).first() {
                    ivt.push(s.clone());
                }
                continue;
            }
            "DebuggableAttribute" => {
                attrs.insert("debuggable_attribute".into(), json!(true));
                continue;
            }
            "SuppressIldasmAttribute" => {
                obf.push("SuppressIldasm".into());
                continue;
            }
            _ => continue,
        };
        // Solo atributos del ensamblado (Parent = Assembly).
        if matches!(
            Coded::HasCustomAttribute.decode(m.get(0x0c, r, 0)),
            Some((0x20, _))
        ) {
            if let Some(s) = sig::attr_strings(m.blob(m.get(0x0c, r, 2))).first() {
                attrs.insert(key.into(), json!(s));
            }
        }
    }
    if !ivt.is_empty() {
        attrs.insert("internals_visible_to".into(), json!(ivt));
    }
    // Tipos y métodos
    let mut types = Vec::new();
    let mut methods = Vec::new();
    let mut weird_names = 0usize;
    let ntypes = m.rows(0x02);
    for t in 1..=ntypes {
        let flags = m.get(0x02, t, 0);
        let name = m.string(m.get(0x02, t, 1));
        if name.chars().any(|c| {
            c.is_control()
                || ('\u{e000}'..='\u{f8ff}').contains(&c)
                || ('\u{2000}'..='\u{206f}').contains(&c)
        }) {
            weird_names += 1;
        }
        let ext = sig::coded_type(m, m.get(0x02, t, 3));
        let kind = if flags & 0x20 != 0 {
            "interface"
        } else if ext == "System.Enum" {
            "enum"
        } else if ext == "System.ValueType" {
            "struct"
        } else if ext == "System.MulticastDelegate" {
            "delegate"
        } else {
            "class"
        };
        let vis = match flags & 7 {
            0 => "internal",
            1 => "public",
            2 => "nested public",
            3 => "nested private",
            4 => "nested family",
            5 => "nested assembly",
            _ => "nested",
        };
        let (ms, me) = m.list_range(0x02, t, 5, 0x06);
        let (fs, fe) = m.list_range(0x02, t, 4, 0x04);
        let full = sig::type_name(m, 0x02, t);
        types.push(json!({ "token": format!("{:#010x}", 0x0200_0000 | t), "name": full, "kind": kind, "visibility": vis, "extends": ext, "abstract": flags & 0x80 != 0, "sealed": flags & 0x100 != 0, "methods": me - ms, "fields": fe - fs }));
        for mr in ms..me {
            if methods.len() >= max_methods {
                break;
            }
            let rva = m.get(0x06, mr, 0);
            let impl_ = m.get(0x06, mr, 1);
            let mf = m.get(0x06, mr, 2);
            let mname = m.string(m.get(0x06, mr, 3));
            let mut fl = Vec::new();
            for (bit, n) in [
                (0x10, "static"),
                (0x40, "virtual"),
                (0x400, "abstract"),
                (0x2000, "pinvoke"),
                (0x0800, "specialname"),
            ] {
                if mf & bit != 0 {
                    fl.push(n);
                }
            }
            match impl_ & 3 {
                1 => fl.push("native"),
                3 => fl.push("runtime"),
                _ => {}
            }
            if impl_ & 0x1000 != 0 {
                fl.push("internalcall");
            }
            let acc = match mf & 7 {
                1 => "private",
                2 => "famandassem",
                3 => "internal",
                4 => "protected",
                5 => "protected internal",
                6 => "public",
                _ => "compilercontrolled",
            };
            methods.push(json!({
                "token": format!("{:#010x}", 0x0600_0000 | mr), "type": full, "name": mname,
                "signature": sig::method_sig(m, m.blob(m.get(0x06, mr, 4)), &mname),
                "rva": if rva != 0 { Some(format!("{rva:#x}")) } else { None }, "access": acc, "flags": fl,
            }));
        }
    }
    if methods.len() >= max_methods && (m.rows(0x06) as usize) > max_methods {
        limits.push(format!(
            "se listan {max_methods} de {} métodos",
            m.rows(0x06)
        ));
    }
    let resources: Vec<Value> = (1..=m.rows(0x28))
        .map(|r| {
            let imp = m.get(0x28, r, 3);
            json!({ "name": m.string(m.get(0x28, r, 2)), "offset": m.get(0x28, r, 0), "public": m.get(0x28, r, 1) & 7 == 1, "embedded": imp == 0 })
        })
        .collect();
    let user_strings: Vec<String> = m
        .all_user_strings(2000)
        .into_iter()
        .map(|(_, s)| s)
        .collect();
    let il_only = img.clr_flags & 1 != 0;
    let mixed = !il_only;
    let r2r = img.managed_native_header.0 != 0;
    let mut native: Vec<String> = modrefs.clone();
    if mixed {
        for i in &img.pe_imports {
            if !native.iter().any(|n| n.eq_ignore_ascii_case(i)) {
                native.push(i.clone());
            }
        }
    }
    if weird_names > ntypes as usize / 4 && ntypes > 8 {
        obf.push(format!(
            "{weird_names} tipos con nombres no imprimibles/unicode"
        ));
    }
    let ep = if img.entry_token != 0 && img.clr_flags & 0x10 == 0 {
        Some(token_label(m, img.entry_token))
    } else {
        None
    };
    if m.streams
        .iter()
        .filter(|s| s.0 == "#~" || s.0 == "#Strings" || s.0 == "#US" || s.0 == "#Blob")
        .count()
        > 4
    {
        obf.push("streams de metadatos duplicados".into());
    }
    if mixed {
        limits.push(if img.vtable_fixups.1 > 0 {
            "no es IL-only: exporta funciones nativas vía VTableFixups (DllExport/C++/CLI); los stubs nativos no se analizan aquí".into()
        } else {
            "ensamblado mixto (C++/CLI): el código nativo no se analiza aquí".into()
        });
    }
    if r2r {
        limits.push(
            "ReadyToRun: además de IL contiene código nativo precompilado (no se desensambla aquí)"
                .into(),
        );
    }
    let v = json!({
        "runtime_version": m.version, "clr_runtime": format!("{}.{}", img.runtime.0, img.runtime.1),
        "flags": { "il_only": il_only, "32bit_required": img.clr_flags & 2 != 0, "strong_name_signed": img.clr_flags & 8 != 0, "native_entrypoint": img.clr_flags & 0x10 != 0, "32bit_preferred": img.clr_flags & 0x20000 != 0 },
        "mixed_mode": mixed, "unmanaged_exports": img.vtable_fixups.1 > 0, "ready_to_run": r2r, "entry_point": ep, "assembly": asm, "module": module, "attributes": attrs,
        "assembly_refs": refs, "module_refs": modrefs, "pinvoke": pinv, "native_dependencies": native,
        "types": types, "methods": methods, "resources": resources, "table_rows": counts,
        "streams": m.streams.iter().map(|(n, o, s)| json!({ "name": n, "offset": o, "size": s })).collect::<Vec<_>>(),
        "user_strings": user_strings, "obfuscation": obf, "metadata_uncompressed": m.uncompressed,
    });
    (v, limits)
}

fn token_label(m: &Metadata<'_>, tok: u32) -> String {
    let row = tok & 0x00ff_ffff;
    if tok >> 24 == 0x06 {
        format!(
            "{}::{}",
            owner_of_method(m, row).unwrap_or_default(),
            m.string(m.get(0x06, row, 3))
        )
    } else {
        format!("{tok:#010x}")
    }
}

/// Busca un método por token (`0x06000012`) o por nombre (`Tipo::Metodo` o `Metodo`).
pub fn find_methods(img: &Image<'_>, q: &str) -> Vec<u32> {
    let m = &img.md;
    if let Some(h) = q.strip_prefix("0x") {
        if let Ok(t) = u32::from_str_radix(h, 16) {
            return if t >> 24 == 6 && (t & 0xff_ffff) <= m.rows(0x06) {
                vec![t & 0xff_ffff]
            } else {
                vec![]
            };
        }
    }
    let (ty, name) = q.rsplit_once("::").map_or((None, q), |(t, n)| (Some(t), n));
    (1..=m.rows(0x06))
        .filter(|&r| m.string(m.get(0x06, r, 3)) == name)
        .filter(|&r| {
            ty.is_none_or(|t| {
                owner_of_method(m, r).is_some_and(|o| o == t || o.ends_with(&format!(".{t}")))
            })
        })
        .take(64)
        .collect()
}

/// CIL de un método (fila MethodDef).
pub fn method_il(img: &Image<'_>, row: u32, max_ins: usize) -> Result<Value, String> {
    let m = &img.md;
    let rva = m.get(0x06, row, 0);
    let name = m.string(m.get(0x06, row, 3));
    let owner = owner_of_method(m, row).unwrap_or_default();
    let sigs = sig::method_sig(m, m.blob(m.get(0x06, row, 4)), &format!("{owner}::{name}"));
    if rva == 0 {
        return Ok(
            json!({ "token": format!("{:#010x}", 0x0600_0000 | row), "signature": sigs, "body": null, "note": "sin cuerpo IL (abstracto, extern, P/Invoke o runtime)" }),
        );
    }
    let off = img
        .rva_to_off(rva)
        .ok_or("RVA del cuerpo fuera de las secciones")?;
    let body = cil::disassemble(m, &img.bytes[off..], max_ins)
        .ok_or("cabecera de cuerpo IL inválida (¿cifrado/ofuscado?)")?;
    let calls: Vec<String> = body
        .instructions
        .iter()
        .filter(|i| {
            matches!(
                i.opcode.as_str(),
                "call" | "callvirt" | "newobj" | "ldftn" | "jmp"
            )
        })
        .filter_map(|i| i.target.clone())
        .collect();
    let strings: Vec<String> = body
        .instructions
        .iter()
        .filter(|i| i.opcode == "ldstr")
        .filter_map(|i| i.target.clone())
        .collect();
    Ok(json!({
        "token": format!("{:#010x}", 0x0600_0000 | row), "signature": sigs, "rva": format!("{rva:#x}"), "file_offset": off,
        "text": cil::render(&body), "calls": calls, "strings": strings, "body": body,
    }))
}

/// Llamadas salientes de cada método (para grafo de llamadas .NET).
pub fn call_edges(img: &Image<'_>, max_methods: usize) -> Vec<(String, String)> {
    let m = &img.md;
    let mut out = Vec::new();
    for r in 1..=m.rows(0x06).min(max_methods as u32) {
        let rva = m.get(0x06, r, 0);
        let Some(off) = (rva != 0).then(|| img.rva_to_off(rva)).flatten() else {
            continue;
        };
        let Some(b) = cil::disassemble(m, &img.bytes[off..], 20_000) else {
            continue;
        };
        let from = format!(
            "{}::{}",
            owner_of_method(m, r).unwrap_or_default(),
            m.string(m.get(0x06, r, 3))
        );
        for i in b.instructions {
            if matches!(i.opcode.as_str(), "call" | "callvirt" | "newobj") {
                if let Some(t) = i.target {
                    out.push((from.clone(), t));
                }
            }
        }
    }
    out
}

pub fn sniff(i: &Input) -> bool {
    is_dotnet(&i.bytes)
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let img = open(&i.bytes)?;
    let (v, limits) = describe(&img, 20_000);
    let mut rep = Report::new("dotnet", "", Value::Null);
    for l in limits {
        rep = rep.limit("dotnet", l);
    }
    rep = rep.loc(
        Location::at_offset(img.md_offset as u64).fact(format!("metadatos {}", img.md.version)),
    );
    for p in v["pinvoke"].as_array().into_iter().flatten().take(200) {
        rep = rep.loc(
            Location::file(p["module"].as_str().unwrap_or("?"))
                .function(p["method"].as_str().unwrap_or("?"))
                .fact(format!(
                    "P/Invoke {}",
                    p["entry_point"].as_str().unwrap_or("")
                )),
        );
    }
    let name = v["assembly"]["name"].as_str().unwrap_or("?").to_string();
    rep.summary = format!(
        "ensamblado .NET {name} {} — {}: {} tipos, {} métodos, {} P/Invoke{}",
        v["assembly"]["version"].as_str().unwrap_or(""),
        v["attributes"]["target_framework"]
            .as_str()
            .unwrap_or(&img.md.version),
        img.md.rows(0x02),
        img.md.rows(0x06),
        img.md.rows(0x1c),
        if v["mixed_mode"] == json!(true) {
            ", mixto"
        } else {
            ""
        }
    );
    rep.coverage = Coverage::complete(u64::from(img.md.rows(0x06)));
    rep.data = v;
    Ok(rep)
}

pub fn kinds() -> Vec<Kind> {
    vec![
        Kind {
            id: "dotnet",
            title: ".NET assembly (metadata, CIL, P/Invoke)",
            inspect,
            sniff,
        },
        Kind {
            id: "dotnet_bundle",
            title: ".NET single-file bundle",
            inspect: bundle::inspect,
            sniff: bundle::sniff,
        },
    ]
}
