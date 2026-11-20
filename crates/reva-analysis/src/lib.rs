//! # reva-analysis
//!
//! Análisis de una imagen Mach-O arm64: funciones, CFG, jump tables, thunks,
//! `noreturn`, stubs, strings, referencias cruzadas y resolución de
//! `objc_msgSend`.
//!
//! ```no_run
//! # use reva_macho::{MachFile, objc::parse_objc};
//! # let data = std::fs::read("App").unwrap_or_default();
//! # let file = MachFile::open(&data).ok();
//! # let img = file.as_ref().and_then(|f| f.image(None).ok());
//! # if let Some(img) = img {
//! let objc = parse_objc(&img);
//! let a = reva_analysis::analyze(&img, &objc);
//! for f in &a.functions {
//!     println!("{:#x} {} ({} callers)", f.start, f.name, a.xrefs_to(f.start).len());
//! }
//! # }
//! ```
#![allow(clippy::indexing_slicing)] // arrays de 31/32 registros indexados con registros < 32

pub mod code;
pub mod dataflow;
pub mod demangle;
pub mod functions;
pub mod listing;
pub mod model;
pub mod strings;
pub mod stubs;
pub mod swift;
pub mod x86;

use code::CodeMap;
use dataflow::{FlowCtx, ObjcIndex};
use functions::{add_seed, discover, Explorer, Seeds, NORETURN_IMPORTS};
pub use model::*;
use reva_core::{Arch, Diagnostics, Va};
use reva_macho::fixups::FixupKind;
use reva_macho::objc::ObjcMetadata;
use reva_macho::symbols::SymbolKind;
use reva_macho::MachO;
use std::collections::{HashMap, HashSet};

/// Resultado completo del análisis.
#[derive(Default)]
pub struct Analysis {
    /// Ordenadas por dirección.
    pub functions: Vec<Function>,
    pub stubs: Vec<Stub>,
    /// Ordenadas por `(to, from)`.
    pub xrefs: Vec<Xref>,
    /// Ordenadas por `(from, to)`.
    xrefs_from: Vec<Xref>,
    /// Ordenados por dirección de la llamada.
    pub msgsends: Vec<MsgSend>,
    pub strings: Vec<StringItem>,
    /// Nombres de direcciones (funciones, stubs, datos).
    pub names: HashMap<Va, String>,
    /// `adrp` → dirección final (para anotar el listado).
    pub adrp_pairs: HashMap<Va, Va>,
    /// `blr`/`br` resueltos a un import.
    pub indirect_names: HashMap<Va, String>,
    /// Accesos a ivars: instrucción → `Clase->_ivar`.
    pub ivar_accesses: HashMap<Va, String>,
    pub coverage: Coverage,
    pub diag: Diagnostics,
    /// Tiempo por fase (segundos).
    pub timings: Vec<(&'static str, f64)>,
    /// Metadatos Swift 5 (tipos, campos, protocolos, conformidades).
    pub swift: swift::SwiftMetadata,
    /// Nombres desenmarañados (forma corta) para direcciones con nombre mangled.
    pub pretty: HashMap<Va, String>,
    /// Forma completa (con tipos) de los nombres desenmarañados.
    pub demangled: HashMap<Va, String>,
    func_by_start: HashMap<Va, usize>,
    string_by_addr: HashMap<Va, usize>,
    /// Bytes de string (CFString.data) → índice.
    string_by_data: HashMap<Va, usize>,
}

fn is_local_label(name: &str) -> bool {
    name.is_empty()
        || name.starts_with("ltmp")
        || name.starts_with("l_")
        || name.starts_with('L')
        || name.starts_with("lCPI")
}

/// Ejecuta todo el análisis sobre `img`.
pub fn analyze(img: &MachO, objc: &ObjcMetadata) -> Analysis {
    let mut a = Analysis::default();
    let mut clock = std::time::Instant::now();
    let mut lap = |name: &'static str, t: &mut Vec<(&'static str, f64)>| {
        t.push((name, clock.elapsed().as_secs_f64()));
        clock = std::time::Instant::now();
    };
    if matches!(img.arch(), Arch::X86_64 | Arch::X86) {
        x86::analyze(img, &mut a);
        lap("x86", &mut a.timings);
        finish_names(img, &mut a);
        lap("swift+demangle", &mut a.timings);
        return a;
    }
    if !matches!(img.arch(), Arch::Arm64 | Arch::Arm64e) {
        a.diag.warn(
            "analysis",
            format!(
                "arquitectura {} aún no soportada por el análisis de código (arm64/arm64e/x86/x86_64)",
                img.arch()
            ),
        );
    }
    if img.is_encrypted() {
        a.diag.warn(
            "analysis",
            "__TEXT cifrado: el análisis de código no es fiable hasta descifrar el binario",
        );
    }
    let code = CodeMap::new(img);

    // ---------- stubs ----------
    a.stubs = stubs::find_stubs(img, &mut a.diag);
    let stub_set: HashSet<Va> = a.stubs.iter().map(|s| s.address).collect();
    let stub_info: HashMap<Va, (String, Option<String>)> = a
        .stubs
        .iter()
        .map(|s| (s.address, (s.name.clone(), s.selector.clone())))
        .collect();
    let noreturn: HashSet<Va> = a
        .stubs
        .iter()
        .filter(|s| NORETURN_IMPORTS.contains(&s.name.as_str()))
        .map(|s| s.address)
        .collect();

    lap("stubs", &mut a.timings);
    // ---------- semillas ----------
    let mut seeds: Seeds = Seeds::new();
    if let Some(e) = img.entry {
        add_seed(&mut seeds, e, FuncSource::Entry);
    }
    for s in &img.symbols {
        if matches!(s.kind, SymbolKind::Local | SymbolKind::External)
            && !is_local_label(&s.name)
            && code.contains(s.address)
        {
            add_seed(&mut seeds, s.address, FuncSource::Symbol);
        }
    }
    for e in &img.exports {
        if let Some(addr) = e.address {
            if code.contains(addr) {
                add_seed(&mut seeds, addr, FuncSource::Export);
            }
        }
    }
    for &f in &img.function_starts {
        add_seed(&mut seeds, f, FuncSource::FunctionStarts);
    }
    let imp_labels = objc.imp_names();
    for &imp in imp_labels.keys() {
        add_seed(&mut seeds, imp, FuncSource::ObjcImp);
    }
    for s in img
        .sections()
        .filter(|s| s.sectname == "__mod_init_func" || s.sectname == "__init_offsets")
        .cloned()
        .collect::<Vec<_>>()
    {
        let len = img.readable_len(s.addr, s.size);
        if s.sectname == "__init_offsets" {
            for i in 0..len / 4 {
                if let Some(off) = img.read_u32(s.addr + i * 4) {
                    add_seed(&mut seeds, img.base + u64::from(off), FuncSource::InitFunc);
                }
            }
        } else {
            let p = img.ptr_size();
            for i in 0..len / p {
                if let Some(t) = img.ptr(s.addr + i * p).addr() {
                    add_seed(&mut seeds, t, FuncSource::InitFunc);
                }
            }
        }
    }

    // ---------- punteros en datos ----------
    let data_xrefs = data_pointers(img, &code);
    let data_ptr_targets: Vec<Va> = {
        let mut v: Vec<Va> = data_xrefs
            .iter()
            .map(|x| x.to)
            .filter(|t| code.contains(*t))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };

    // ---------- funciones ----------
    let mut ex = Explorer {
        img,
        code: &code,
        stubs: &stub_set,
        starts: HashSet::new(),
        noreturn,
    };
    lap("semillas+punteros", &mut a.timings);
    let found = discover(&mut ex, seeds, &data_ptr_targets, &mut a.diag);
    lap("funciones+CFG", &mut a.timings);

    // Nombres de símbolos (prefiere externos y no-etiquetas).
    let mut sym_names: HashMap<Va, String> = HashMap::new();
    for s in &img.symbols {
        if matches!(s.kind, SymbolKind::Local | SymbolKind::External) && !is_local_label(&s.name) {
            let e = sym_names.entry(s.address).or_insert_with(|| s.name.clone());
            if s.kind == SymbolKind::External {
                *e = s.name.clone();
            }
        }
    }
    for st in &a.stubs {
        a.names.insert(st.address, st.name.clone());
    }
    let mut funcs: Vec<Function> = Vec::with_capacity(found.len());
    let mut explored_calls: Vec<Vec<Va>> = Vec::with_capacity(found.len());
    for (mut f, e) in found {
        f.objc_method = imp_labels.get(&f.start).cloned();
        f.name = sym_names
            .get(&f.start)
            .cloned()
            .or_else(|| f.objc_method.clone())
            .unwrap_or_else(|| format!("sub_{:X}", f.start));
        explored_calls.push(e.calls.iter().chain(e.tail_calls.iter()).copied().collect());
        funcs.push(f);
    }
    for f in &funcs {
        a.names.insert(f.start, f.name.clone());
    }
    // Thunks sin nombre: j_<destino>
    for f in &mut funcs {
        if let Some(t) = f.thunk_to {
            if f.name.starts_with("sub_") {
                if let Some(n) = a.names.get(&t) {
                    f.name = format!("j_{n}");
                }
            }
        }
    }
    for f in &funcs {
        a.names.insert(f.start, f.name.clone());
    }

    // ---------- dataflow ----------
    let oix = ObjcIndex::new(objc);
    let methname_ranges: Vec<(Va, Va)> = img
        .sections_named("__objc_methname")
        .map(|s| (s.addr, s.addr + s.size))
        .collect();
    let ctx = FlowCtx {
        img,
        objc: &oix,
        stubs: &stub_info,
        imports: Default::default(),
        methname_ranges,
    };
    let mut xrefs: Vec<Xref> = Vec::new();
    for (f, calls) in funcs.iter_mut().zip(explored_calls) {
        let r = dataflow::run(&ctx, f);
        let mut callees: Vec<Va> = calls.into_iter().chain(r.callees).collect();
        callees.sort_unstable();
        callees.dedup();
        f.callees = callees;
        for jt in &f.jump_tables {
            for &t in &jt.targets {
                xrefs.push(Xref {
                    from: jt.branch,
                    to: t,
                    kind: XrefKind::JumpTable,
                });
            }
            xrefs.push(Xref {
                from: jt.branch,
                to: jt.table,
                kind: XrefKind::Read,
            });
        }
        xrefs.extend(r.xrefs);
        a.msgsends.extend(r.msgsends);
        a.adrp_pairs.extend(r.adrp_pairs);
        a.indirect_names.extend(r.indirect_names);
        a.ivar_accesses.extend(r.ivar_accesses);
    }
    xrefs.extend(data_xrefs);
    a.msgsends.sort_by_key(|m| m.call);
    lap("dataflow", &mut a.timings);

    // ---------- strings ----------
    a.strings = strings::extract(img);
    // lld funde __objc_classname/__objc_methtype en __cstring: reclasificar con los metadatos.
    let mut class_names: HashSet<&str> = objc.classes.iter().map(|c| c.name.as_str()).collect();
    class_names.extend(objc.protocols.iter().map(|p| p.name.as_str()));
    class_names.extend(objc.categories.iter().map(|c| c.name.as_str()));
    let mut type_encs: HashSet<&str> = HashSet::new();
    for c in &objc.classes {
        type_encs.extend(c.all_methods().map(|(_, m)| m.types.as_str()));
        type_encs.extend(c.ivars.iter().map(|i| i.type_encoding.as_str()));
        type_encs.extend(c.properties.iter().map(|p| p.attributes.as_str()));
        type_encs.extend(c.ivars.iter().map(|i| i.name.as_str()));
        type_encs.extend(c.properties.iter().map(|p| p.name.as_str()));
    }
    for p in &objc.protocols {
        type_encs.extend(p.methods.iter().map(|m| m.types.as_str()));
    }
    for st in &mut a.strings {
        if st.kind == StringKind::CString {
            if class_names.contains(st.value.as_str()) {
                st.kind = StringKind::ObjcClassName;
                st.category = StringCategory::ClassName;
            } else if type_encs.contains(st.value.as_str()) {
                st.kind = StringKind::ObjcMethType;
                st.category = StringCategory::TypeEncoding;
            }
        }
    }
    for (i, s) in a.strings.iter().enumerate() {
        a.string_by_addr.insert(s.address, i);
        if let Some(d) = s.data_address {
            a.string_by_data.insert(d, i);
        }
    }

    lap("strings", &mut a.timings);
    // ---------- nombres de datos ----------
    for (&addr, name) in &sym_names {
        a.names.entry(addr).or_insert_with(|| name.clone());
    }
    // Nombres semánticos: sustituyen a los internos del compilador
    // (`_OBJC_SELECTOR_REFERENCES_.37`, `l__unnamed_cfstring_`…).
    let internal = |n: &str| {
        n.starts_with("_OBJC_SELECTOR_REFERENCES_")
            || n.starts_with("_OBJC_CLASSLIST_REFERENCES_")
            || n.starts_with("l_")
            || n.starts_with("__OBJC_")
            || n.starts_with("_OBJC_CLASSLIST_SUP_REFS_")
    };
    let semantic = |addr: Va, name: String, names: &mut HashMap<Va, String>| {
        if names.get(&addr).is_none_or(|n| internal(n)) {
            names.insert(addr, name);
        }
    };
    for (addr, sel) in &objc.selrefs {
        semantic(*addr, format!("selRef_{sel}"), &mut a.names);
    }
    for (addr, cls) in &objc.classrefs {
        semantic(*addr, format!("classRef_{cls}"), &mut a.names);
    }
    for (addr, p) in superrefs(img, objc) {
        semantic(addr, format!("superRef_{p}"), &mut a.names);
    }
    for s in &a.strings {
        if s.kind == StringKind::CFString {
            semantic(
                s.address,
                format!("cfstr_{}", ident(&s.value)),
                &mut a.names,
            );
        }
    }
    for f in &funcs {
        for jt in &f.jump_tables {
            a.names
                .entry(jt.table)
                .or_insert_with(|| format!("jpt_{:X}", jt.branch));
        }
    }

    // ---------- xrefs ----------
    xrefs.sort_unstable_by_key(|x| (x.to, x.from, x.kind));
    xrefs.dedup();
    a.xrefs_from = xrefs.clone();
    a.xrefs_from
        .sort_unstable_by_key(|x| (x.from, x.to, x.kind));
    a.xrefs = xrefs;

    lap("xrefs+nombres", &mut a.timings);
    // ---------- cobertura ----------
    a.coverage = coverage(&code, &funcs);
    a.func_by_start = funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.start, i))
        .collect();
    a.functions = funcs;
    lap("cobertura", &mut a.timings);
    finish_names(img, &mut a);
    lap("swift+demangle", &mut a.timings);
    a
}

/// Metadatos Swift y nombres desenmarañados (común a todas las ISAs).
fn finish_names(img: &MachO, a: &mut Analysis) {
    a.swift = swift::parse_swift(img);
    for t in &a.swift.types {
        a.names
            .entry(t.address)
            .or_insert_with(|| format!("nominal type descriptor for {}", t.full_name));
        if let Some(f) = t.access_function {
            let generic = a.names.get(&f).is_none_or(|n| n.starts_with("sub_"));
            if generic {
                a.names
                    .insert(f, format!("type metadata accessor for {}", t.full_name));
            }
        }
        for (i, m) in t.methods.iter().enumerate() {
            let generic = a.names.get(&m.imp).is_none_or(|n| n.starts_with("sub_"));
            if generic {
                a.names
                    .insert(m.imp, format!("{}.{}#{i}", t.full_name, m.kind));
            }
        }
    }
    for p in &a.swift.protocols {
        a.names
            .entry(p.address)
            .or_insert_with(|| format!("protocol descriptor for {}", p.full_name));
    }
    let renamed: Vec<(Va, String)> = a
        .functions
        .iter()
        .filter(|f| f.name.starts_with("sub_"))
        .filter_map(|f| {
            a.names
                .get(&f.start)
                .filter(|n| !n.starts_with("sub_"))
                .map(|n| (f.start, n.clone()))
        })
        .collect();
    for (va, n) in renamed {
        if let Some(&i) = a.func_by_start.get(&va) {
            if let Some(f) = a.functions.get_mut(i) {
                f.name = n;
            }
        }
    }
    let mut pretty = HashMap::new();
    let mut full = HashMap::new();
    for (&va, n) in &a.names {
        if demangle::language(n).is_some() {
            if let Some(d) = demangle::demangle(n) {
                full.insert(va, d);
                if let Some(s) = demangle::demangle_short(n) {
                    pretty.insert(va, s);
                }
            }
        }
    }
    for s in &a.stubs {
        if demangle::language(&s.name).is_some() {
            if let Some(d) = demangle::demangle(&s.name) {
                full.insert(s.address, d);
                if let Some(sh) = demangle::demangle_short(&s.name) {
                    pretty.insert(s.address, sh);
                }
            }
        }
    }
    a.pretty = pretty;
    a.demangled = full;
}

/// `__objc_superrefs`: dirección → nombre de la clase referenciada.
fn superrefs(img: &MachO, objc: &ObjcMetadata) -> Vec<(Va, String)> {
    let by_addr: HashMap<Va, &str> = objc
        .classes
        .iter()
        .map(|c| (c.address, c.name.as_str()))
        .collect();
    let mut out = Vec::new();
    for s in img
        .sections_named("__objc_superrefs")
        .cloned()
        .collect::<Vec<_>>()
    {
        let p = img.ptr_size();
        for i in 0..img.readable_len(s.addr, s.size) / p {
            let at = s.addr + i * p;
            if let Some(n) = img.ptr(at).addr().and_then(|c| by_addr.get(&c)) {
                out.push((at, (*n).to_string()));
            }
        }
    }
    out
}

/// Identificador corto a partir de un string (para nombres `cfstr_…`).
pub fn ident(s: &str) -> String {
    let mut out = String::new();
    let mut up = true;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(if up { c.to_ascii_uppercase() } else { c });
            up = false;
        } else {
            up = true;
        }
        if out.len() >= 32 {
            break;
        }
    }
    if out.is_empty() {
        out.push_str("Str");
    }
    out
}

/// Punteros almacenados en secciones de datos (rebases chained o escaneo).
fn data_pointers(img: &MachO, code: &CodeMap) -> Vec<Xref> {
    let mut out = Vec::new();
    let lo = img
        .segments
        .iter()
        .filter(|s| s.vmsize > 0 && s.segname != "__PAGEZERO")
        .map(|s| s.vmaddr)
        .min()
        .unwrap_or(0);
    let hi = img
        .segments
        .iter()
        .filter(|s| s.segname != "__LINKEDIT")
        .map(|s| s.vmaddr + s.vmsize)
        .max()
        .unwrap_or(0);
    // ELF/PE: las relocaciones dicen exactamente dónde hay punteros.
    if !img.relocs.is_empty() {
        let mut v: Vec<(Va, u64)> = img.relocs.iter().map(|(&a, &b)| (a, b)).collect();
        v.sort_unstable();
        for (from, t) in v {
            if !code.contains(from) && t >= lo && t < hi {
                out.push(Xref {
                    from,
                    to: t,
                    kind: XrefKind::DataPtr,
                });
            }
        }
        return out;
    }
    if let Some(ch) = &img.chained {
        for f in &ch.fixups {
            if let FixupKind::Rebase { target, .. } = f.kind {
                let t = target & 0x00ff_ffff_ffff_ffff;
                if !code.contains(f.location) && t >= lo && t < hi {
                    out.push(Xref {
                        from: f.location,
                        to: t,
                        kind: XrefKind::DataPtr,
                    });
                }
            }
        }
        return out;
    }
    // Sin chained fixups: escaneo de palabras alineadas en segmentos de datos.
    let p = img.ptr_size();
    let secs: Vec<_> = img
        .sections()
        .filter(|s| {
            (s.segname.starts_with("__DATA") || s.segname.starts_with("__AUTH")) && !s.is_zerofill()
        })
        .cloned()
        .collect();
    for s in secs {
        let len = img.readable_len(s.addr, s.size);
        for i in 0..len / p {
            let at = s.addr + i * p;
            if let Some(t) = img.ptr(at).addr() {
                if t >= lo && t < hi && t != 0 {
                    out.push(Xref {
                        from: at,
                        to: t,
                        kind: XrefKind::DataPtr,
                    });
                }
            }
        }
    }
    out
}

fn coverage(code: &CodeMap, funcs: &[Function]) -> Coverage {
    let mut cov = Coverage {
        code_bytes: code.total_bytes(),
        ..Default::default()
    };
    let mut covered: Vec<(Va, Va)> = funcs
        .iter()
        .flat_map(|f| f.blocks.iter().map(|b| (b.start, b.end)))
        .collect();
    covered.sort_unstable();
    let mut merged: Vec<(Va, Va)> = Vec::new();
    for (s, e) in covered {
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    cov.analyzed_bytes = merged.iter().map(|(s, e)| e - s).sum();
    for r in &code.ranges {
        let mut pc = r.start;
        let mut hole_start: Option<Va> = None;
        let mut mi = merged.partition_point(|m| m.1 <= r.start);
        while pc < r.end {
            while merged.get(mi).is_some_and(|m| m.1 <= pc) {
                mi += 1;
            }
            let in_func = merged.get(mi).is_some_and(|m| pc >= m.0 && pc < m.1);
            if in_func {
                if let Some(h) = hole_start.take() {
                    cov.holes.push((h, pc - h));
                }
            } else if code.word(pc).is_some_and(code::is_padding) {
                cov.padding_bytes += 4;
                if let Some(h) = hole_start.take() {
                    cov.holes.push((h, pc - h));
                }
            } else if hole_start.is_none() {
                hole_start = Some(pc);
            }
            pc += 4;
        }
        if let Some(h) = hole_start {
            cov.holes.push((h, r.end - h));
        }
    }
    cov
}

impl Analysis {
    /// Función que empieza exactamente en `va`.
    pub fn function(&self, va: Va) -> Option<&Function> {
        self.func_by_start
            .get(&va)
            .and_then(|&i| self.functions.get(i))
    }

    /// Función que contiene `va`.
    pub fn function_containing(&self, va: Va) -> Option<&Function> {
        if let Some(f) = self.function(va) {
            return Some(f);
        }
        let i = self.functions.partition_point(|f| f.start <= va);
        // Busca hacia atrás unas pocas funciones (pueden solaparse).
        self.functions
            .get(i.saturating_sub(8)..i)?
            .iter()
            .rev()
            .find(|f| f.contains(va))
    }

    /// Todas las referencias hacia `va`.
    pub fn xrefs_to(&self, va: Va) -> &[Xref] {
        let lo = self.xrefs.partition_point(|x| x.to < va);
        let hi = self.xrefs.partition_point(|x| x.to <= va);
        self.xrefs.get(lo..hi).unwrap_or(&[])
    }

    /// Referencias desde la instrucción/dato en `va`.
    pub fn xrefs_from(&self, va: Va) -> &[Xref] {
        let lo = self.xrefs_from.partition_point(|x| x.from < va);
        let hi = self.xrefs_from.partition_point(|x| x.from <= va);
        self.xrefs_from.get(lo..hi).unwrap_or(&[])
    }

    /// Referencias desde cualquier dirección del rango `[start, end)`.
    pub fn xrefs_from_range(&self, start: Va, end: Va) -> &[Xref] {
        let lo = self.xrefs_from.partition_point(|x| x.from < start);
        let hi = self.xrefs_from.partition_point(|x| x.from < end);
        self.xrefs_from.get(lo..hi).unwrap_or(&[])
    }

    /// ¿Es `s` el contenido de una CFString? (se lista a través de la CFString)
    pub fn is_cfstring_backing(&self, s: &StringItem) -> bool {
        s.kind != StringKind::CFString && self.string_by_data.contains_key(&s.address)
    }

    /// String que empieza en `va` (incluye CFStrings por su struct o sus bytes).
    pub fn string_at(&self, va: Va) -> Option<&StringItem> {
        self.string_by_addr
            .get(&va)
            .or_else(|| self.string_by_data.get(&va))
            .and_then(|&i| self.strings.get(i))
    }

    /// Referencias a una string (a su dirección y, si es CFString, a sus bytes).
    pub fn string_xrefs(&self, s: &StringItem) -> Vec<Xref> {
        let mut v: Vec<Xref> = self
            .xrefs_to(s.address)
            .iter()
            .filter(|x| x.kind != XrefKind::DataPtr || s.kind == StringKind::CFString)
            .copied()
            .collect();
        // Refs indirectas: a través de punteros (selrefs, CFStrings, tablas).
        for x in self
            .xrefs_to(s.address)
            .iter()
            .filter(|x| x.kind == XrefKind::DataPtr)
        {
            v.extend(
                self.xrefs_to(x.from)
                    .iter()
                    .filter(|y| y.kind != XrefKind::DataPtr)
                    .copied(),
            );
        }
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn msgsend_at(&self, call: Va) -> Option<&MsgSend> {
        self.msgsends
            .binary_search_by_key(&call, |m| m.call)
            .ok()
            .and_then(|i| self.msgsends.get(i))
    }

    pub fn name(&self, va: Va) -> Option<&str> {
        self.names.get(&va).map(String::as_str)
    }

    /// Nombre para mostrar: desenmarañado (corto) si es Swift/C++/Rust, si no el nombre.
    pub fn display_name(&self, va: Va) -> Option<&str> {
        self.pretty
            .get(&va)
            .map(String::as_str)
            .or_else(|| self.name(va))
    }

    /// Nombre o `nombre+0xoff` relativo a la función que contiene `va`.
    pub fn describe(&self, va: Va) -> String {
        if let Some(n) = self.name(va) {
            return n.to_string();
        }
        match self.function_containing(va) {
            Some(f) => format!("{}+{:#x}", f.name, va - f.start),
            None => format!("{va:#x}"),
        }
    }

    /// Resuelve `0x1000…`, `1000…`, un nombre exacto o `-[Clase sel]`.
    pub fn resolve(&self, query: &str) -> Option<Va> {
        let q = query.trim();
        if let Some(h) = q.strip_prefix("0x").or_else(|| q.strip_prefix("0X")) {
            return u64::from_str_radix(h, 16).ok();
        }
        if let Some(f) = self
            .functions
            .iter()
            .find(|f| f.name == q || f.objc_method.as_deref() == Some(q))
        {
            return Some(f.start);
        }
        if let Some((&va, _)) = self.names.iter().find(|(_, n)| n.as_str() == q) {
            return Some(va);
        }
        if q.len() >= 6 && q.chars().all(|c| c.is_ascii_hexdigit()) {
            return u64::from_str_radix(q, 16).ok();
        }
        None
    }
}
