//! Las 14 etapas de ANALIZAR TODO.

use crate::crypto::{self, LIBS};
use crate::util::*;
use crate::*;
use reva_analysis::{BlockEnd, FuncSource, Function, StringCategory, StringKind, XrefKind};
use reva_arch::arm64::{decode, Op};
use reva_macho::commands::Segment;
use reva_macho::fixups::FixupKind;
use reva_macho::symbols::SymbolKind;
use reva_macho::Ptr;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

pub fn run_stage(c: &Ctx, st: Stage) -> StageResult {
    match st {
        Stage::Format => format(c),
        Stage::Symbols => symbols(c),
        Stage::Classes => classes(c),
        Stage::Functions => functions(c),
        Stage::Strings => strings(c),
        Stage::CallGraph => callgraph(c),
        Stage::EntryPoints => entrypoints(c),
        Stage::Resources => resources(c),
        Stage::Crypto => crypto_stage(c),
        Stage::Network => network(c),
        Stage::Persistence => persistence(c),
        Stage::ControlFlow => control(c),
        Stage::Obfuscation => obfuscation(c),
        Stage::Report => StageResult::new(Stage::Report),
    }
}

// =====================================================================
// Librerías detectadas (compartido por 1, 9, 10 y 14)
// =====================================================================

#[derive(Debug, Clone)]
pub struct LibHit {
    pub name: &'static str,
    pub kind: &'static str,
    pub version: Option<String>,
    pub evidence: String,
    pub address: Option<Va>,
}

pub fn detect_libs<'x>(c: &'x Ctx) -> &'x [LibHit] {
    c.libs.get_or_init(|| detect_libs_uncached(c))
}

fn detect_libs_uncached(c: &Ctx) -> Vec<LibHit> {
    let mut hay: Vec<(&str, Option<Va>)> = Vec::new();
    hay.extend(
        c.user_strings()
            .map(|s| (s.value.as_str(), Some(s.address))),
    );
    hay.extend(
        c.img
            .symbols
            .iter()
            .map(|s| (s.name.as_str(), (s.address != 0).then_some(s.address))),
    );
    hay.extend(
        c.an.stubs
            .iter()
            .map(|s| (s.name.as_str(), Some(s.address))),
    );
    hay.extend(
        c.objc
            .classes
            .iter()
            .map(|k| (k.name.as_str(), Some(k.address))),
    );
    // Un único autómata con todas las agujas: una pasada por string.
    let mut owner: Vec<usize> = Vec::new();
    let mut pats: Vec<&str> = Vec::new();
    for (li, lib) in LIBS.iter().enumerate() {
        for n in lib.needles {
            pats.push(n);
            owner.push(li);
        }
    }
    let Ok(ac) = aho_corasick::AhoCorasick::new(&pats) else {
        return Vec::new();
    };
    let mut first: Vec<Option<usize>> = vec![None; LIBS.len()];
    for (hi, (h, _)) in hay.iter().enumerate() {
        for m in ac.find_overlapping_iter(*h) {
            if let Some(slot) = owner
                .get(m.pattern().as_usize())
                .and_then(|&li| first.get_mut(li))
            {
                slot.get_or_insert(hi);
            }
        }
    }
    let mut out = Vec::new();
    for (lib, hit) in LIBS.iter().zip(first) {
        let Some((h, addr)) = hit.and_then(|i| hay.get(i)) else {
            continue;
        };
        let version = lib
            .version_prefix
            .and_then(|p| hay.iter().find_map(|(s, _)| crypto::version_after(s, p)));
        out.push(LibHit {
            name: lib.name,
            kind: lib.kind,
            version,
            evidence: short(h, 80),
            address: *addr,
        });
    }
    out
}

// =====================================================================
// 1. Formato y estructura
// =====================================================================

fn format(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Format);
    let img = c.img;
    let h = &img.header;
    r.fact("Fichero", &c.file);
    r.fact("Tipo", c.img.type_label());
    r.fact("Arquitectura", img.arch());
    r.fact("Tamaño del slice", format!("{} bytes", img.data.len()));
    if let Some(u) = &img.uuid {
        r.fact("UUID", u);
    }
    if let Some(b) = &img.build {
        r.fact(
            "Plataforma",
            format!("{} {} (SDK {})", b.platform, b.minos, b.sdk),
        );
        let tools: Vec<String> = b.tools.iter().map(|(n, v)| format!("{n} {v}")).collect();
        if !tools.is_empty() {
            r.fact("Enlazado con", tools.join(", "));
        }
    } else if let Some((p, v)) = &img.min_version {
        r.fact("Plataforma", format!("{p} {v}"));
    }
    if let Some(sv) = &img.source_version {
        r.fact("LC_SOURCE_VERSION", sv);
    }
    if let Some(id) = &img.id_dylib {
        r.fact("Install name", &id.name);
    }
    r.fact("Flags", h.flag_names().join(" "));
    r.fact(
        "Segmentos / secciones",
        format!("{} / {}", img.segments.len(), img.section_count()),
    );
    r.fact("Fixups", format!("{:?}", img.fixup_style));

    // Cifrado
    match img.encryption {
        Some(e) if e.cryptid != 0 => {
            r.fact("Cifrado", format!("SÍ (cryptid={})", e.cryptid));
            r.findings.push(
                Finding::new(Stage::Format, "format.encrypted", Severity::High, Confidence::High, "Binario cifrado (FairPlay)", format!("__TEXT está cifrado en [{:#x}, +{:#x}): el código y las strings no son legibles.", e.cryptoff, e.cryptsize))
                    .undo("Obtén una copia descifrada (volcado de memoria del proceso en un dispositivo) y vuelve a analizarla."),
            );
        }
        Some(_) => r.fact("Cifrado", "no (cryptid=0)"),
        None => r.fact("Cifrado", "sin LC_ENCRYPTION_INFO"),
    }

    // Permisos de segmentos
    for s in &img.segments {
        if s.initprot & 2 != 0 && s.initprot & 4 != 0 {
            r.findings.push(
                Finding::new(
                    Stage::Format,
                    "format.wx_segment",
                    Severity::High,
                    Confidence::High,
                    format!("Segmento {} escribible y ejecutable", s.segname),
                    format!(
                        "Permisos iniciales {} (W+X): permite modificar código en memoria.",
                        Segment::prot_string(s.initprot)
                    ),
                )
                .at(s.vmaddr),
            );
        }
    }
    if h.filetype == reva_macho::header::FileType::Execute && h.flags & 0x200000 == 0 {
        r.findings.push(Finding::new(
            Stage::Format,
            "format.no_pie",
            Severity::Medium,
            Confidence::High,
            "Ejecutable sin PIE",
            "Sin MH_PIE: se carga en dirección fija (sin ASLR).",
        ));
    }
    if h.flags & 0x20000 != 0 {
        r.findings.push(Finding::new(
            Stage::Format,
            "format.exec_stack",
            Severity::High,
            Confidence::High,
            "Pila ejecutable",
            "MH_ALLOW_STACK_EXECUTION activo.",
        ));
    }

    // Firma y entitlements
    let cs = codesign::parse(img);
    if cs.present {
        r.fact(
            "Firma",
            if cs.adhoc {
                "ad-hoc".to_string()
            } else if cs.has_cms {
                "con certificado (CMS)".into()
            } else {
                "presente".into()
            },
        );
        if let Some(id) = &cs.identifier {
            r.fact("Identificador", id);
        }
        if let Some(t) = &cs.team_id {
            r.fact("Team ID", t);
        }
    } else {
        r.fact("Firma", "sin firma");
        r.findings.push(Finding::new(
            Stage::Format,
            "format.unsigned",
            Severity::Info,
            Confidence::High,
            "Sin firma de código",
            "No hay LC_CODE_SIGNATURE: el binario debe firmarse para ejecutarse en iOS.",
        ));
    }
    if let Some(xml) = &cs.entitlements_xml {
        let keys = plist_keys(xml);
        let mut t = Table::new("Entitlements", &["Clave", "Valor"]);
        for (k, v) in &keys {
            t.rows.push(vec![Cell::t(k), Cell::t(v)]);
            let risky = match (k.as_str(), v.as_str()) {
                ("get-task-allow", "true") => Some((
                    Severity::Medium,
                    "La app permite que un depurador se adjunte (build de desarrollo).",
                )),
                ("task_for_pid-allow", _)
                | ("platform-application", _)
                | ("com.apple.private.security.no-sandbox", _) => {
                    Some((Severity::High, "Entitlement con privilegios de sistema."))
                }
                ("com.apple.security.cs.disable-library-validation", _)
                | ("dynamic-codesigning", _) => Some((
                    Severity::High,
                    "Permite cargar o generar código no firmado.",
                )),
                (k, _) if k.starts_with("com.apple.private.") => {
                    Some((Severity::Medium, "Entitlement privado de Apple."))
                }
                _ => None,
            };
            if let Some((sev, why)) = risky {
                r.findings.push(
                    Finding::new(
                        Stage::Format,
                        "format.entitlement",
                        sev,
                        Confidence::High,
                        format!("Entitlement {k}"),
                        why,
                    )
                    .evidence(vec![Evidence::text(format!("{k} = {v}"))]),
                );
            }
        }
        r.tables.push(t);
    }

    // Dependencias
    let mut deps = Table::new("Librerías enlazadas", &["#", "Tipo", "Librería", "Versión"]);
    for (i, d) in img.dylibs.iter().enumerate() {
        deps.rows.push(vec![
            Cell::t((i + 1).to_string()),
            Cell::t(format!("{:?}", d.kind).to_lowercase()),
            Cell::t(&d.name),
            Cell::t(&d.current_version),
        ]);
    }
    r.fact("Librerías dinámicas", img.dylibs.len());
    if !img.rpaths.is_empty() {
        r.fact("@rpath", img.rpaths.join(", "));
    }
    if !deps.rows.is_empty() {
        r.tables.push(deps);
    }
    let libs = detect_libs(c);
    if !libs.is_empty() {
        let mut t = Table::new(
            "Librerías detectadas por huella (estáticas o embebidas)",
            &["Librería", "Tipo", "Versión", "Evidencia"],
        );
        for l in libs {
            let ev = match l.address {
                Some(a) => Cell::a(&l.evidence, a),
                None => Cell::t(&l.evidence),
            };
            t.rows.push(vec![
                Cell::t(l.name),
                Cell::t(l.kind),
                Cell::t(l.version.clone().unwrap_or_else(|| "—".into())),
                ev,
            ]);
        }
        r.tables.push(t);
    }
    r
}

// =====================================================================
// 2. Símbolos y exportaciones
// =====================================================================

fn symbols(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Symbols);
    let img = c.img;
    let a = c.an;
    let count = |k: SymbolKind| img.symbols.iter().filter(|s| s.kind == k).count();
    let local_code = img
        .symbols
        .iter()
        .filter(|s| {
            s.kind == SymbolKind::Local
                && a.function(s.address).is_some()
                && !s.name.starts_with("ltmp")
        })
        .count();
    r.fact("Símbolos", img.symbols.len());
    r.fact(
        "Locales / externos / importados",
        format!(
            "{} / {} / {}",
            count(SymbolKind::Local),
            count(SymbolKind::External),
            count(SymbolKind::Undefined)
        ),
    );
    r.fact("Exports", img.exports.len());
    r.fact("Function starts", img.function_starts.len());
    let unnamed = a
        .functions
        .iter()
        .filter(|f| f.name.starts_with("sub_") || f.name.starts_with("j_sub_"))
        .count();
    let from_objc = a
        .functions
        .iter()
        .filter(|f| f.source == FuncSource::ObjcImp)
        .count();
    r.fact(
        "Funciones sin nombre (sub_)",
        format!("{unnamed} de {}", a.functions.len()),
    );
    r.fact("Nombradas desde metadatos ObjC", from_objc);
    if let Some(ch) = &img.chained {
        let auth = ch
            .fixups
            .iter()
            .filter(|f| {
                matches!(
                    f.kind,
                    FixupKind::Rebase { pac: Some(_), .. } | FixupKind::Bind { pac: Some(_), .. }
                )
            })
            .count();
        let fmts: BTreeSet<&str> = ch.segments.iter().map(|s| s.pointer_format_name).collect();
        r.fact(
            "Chained fixups",
            format!(
                "{} rebases, {} binds, {} imports ({})",
                ch.rebase_count(),
                ch.bind_count(),
                ch.imports.len(),
                fmts.into_iter().collect::<Vec<_>>().join(", ")
            ),
        );
        r.fact("Punteros autenticados (PAC)", auth);
    } else {
        r.fact("Binds clásicos", img.binds.len());
    }
    if local_code == 0 && a.functions.len() > 5 {
        r.findings.push(
            Finding::new(Stage::Symbols, "symbols.stripped", Severity::Low, Confidence::High, "Binario sin símbolos locales (stripped)", format!("{unnamed} de {} funciones no tienen nombre; {from_objc} se nombraron con los metadatos ObjC.", a.functions.len()))
                .undo("Renombra con N a partir de strings, selectores y llamadas; exporta los nombres para reutilizarlos en versiones nuevas (diff)."),
        );
    }
    // Imports por librería
    let mut by_lib: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut weak = Vec::new();
    match &img.chained {
        Some(ch) => {
            for i in &ch.imports {
                by_lib
                    .entry(
                        img.library_name(i.lib_ordinal)
                            .unwrap_or_else(|| "?".into()),
                    )
                    .or_default()
                    .push(i.name.clone());
                if i.weak {
                    weak.push(i.name.clone());
                }
            }
        }
        None => {
            for s in img
                .symbols
                .iter()
                .filter(|s| s.kind == SymbolKind::Undefined)
            {
                by_lib
                    .entry(
                        s.lib_ordinal
                            .and_then(|o| img.library_name(o))
                            .unwrap_or_else(|| "?".into()),
                    )
                    .or_default()
                    .push(s.name.clone());
                if s.weak {
                    weak.push(s.name.clone());
                }
            }
        }
    }
    let mut t = Table::new("Imports por librería", &["Librería", "Nº", "Ejemplos"]);
    for (lib, mut names) in by_lib {
        names.sort();
        names.dedup();
        t.rows.push(vec![
            Cell::t(lib),
            Cell::t(names.len().to_string()),
            Cell::t(names.iter().take(8).cloned().collect::<Vec<_>>().join(", ")),
        ]);
    }
    r.tables.push(t);
    if !weak.is_empty() {
        r.findings.push(
            Finding::new(
                Stage::Symbols,
                "symbols.weak",
                Severity::Info,
                Confidence::High,
                format!("{} imports débiles", weak.len()),
                "Símbolos opcionales: el código comprueba si existen en tiempo de ejecución.",
            )
            .evidence(
                weak.iter()
                    .take(10)
                    .map(|w| Evidence::text(w.clone()))
                    .collect(),
            ),
        );
    }
    r
}

// =====================================================================
// 3. Clases y objetos
// =====================================================================

fn classes(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Classes);
    let o = c.objc;
    let sw = &c.an.swift;
    if !sw.types.is_empty() {
        let count =
            |k: reva_analysis::swift::SwiftKind| sw.types.iter().filter(|t| t.kind == k).count();
        r.fact(
            "Tipos Swift",
            format!(
                "{} ({} clases, {} structs, {} enums), {} protocolos",
                sw.types.len(),
                count(reva_analysis::swift::SwiftKind::Class),
                count(reva_analysis::swift::SwiftKind::Struct),
                count(reva_analysis::swift::SwiftKind::Enum),
                sw.protocols.len()
            ),
        );
        let mut t = Table::new(
            "Tipos Swift",
            &["Tipo", "Clase", "Campos", "Métodos", "Conforma a"],
        );
        for ty in sw.types.iter().take(500) {
            t.rows.push(vec![
                Cell::a(&ty.full_name, ty.address),
                Cell::t(ty.kind.keyword()),
                Cell::t(
                    ty.fields
                        .iter()
                        .map(|f| format!("{}: {}", f.name, f.type_name))
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                Cell::t(ty.methods.len().to_string()),
                Cell::t(ty.conformances.join(", ")),
            ]);
        }
        r.tables.push(t);
    }
    r.fact("Clases", o.classes.len());
    r.fact("Categorías", o.categories.len());
    r.fact("Protocolos", o.protocols.len());
    r.fact("Métodos", o.total_methods());
    r.fact(
        "Ivars",
        o.classes.iter().map(|k| k.ivars.len()).sum::<usize>(),
    );
    r.fact(
        "Propiedades",
        o.classes.iter().map(|k| k.properties.len()).sum::<usize>(),
    );
    let swift = o.classes.iter().filter(|k| k.is_swift).count();
    let swift_secs: Vec<String> = c
        .img
        .sections()
        .filter(|s| s.sectname.starts_with("__swift5"))
        .map(|s| s.sectname.clone())
        .collect();
    if swift > 0 || !swift_secs.is_empty() {
        r.fact(
            "Swift",
            format!(
                "{swift} clases Swift · secciones: {}",
                swift_secs.join(", ")
            ),
        );
    }
    let cpp = c
        .img
        .symbols
        .iter()
        .filter(|s| s.name.starts_with("__Z"))
        .count();
    if cpp > 0 {
        r.fact("Símbolos C++ (Itanium)", cpp);
    }
    let overriding: Vec<_> = o
        .categories
        .iter()
        .filter(|c| !c.overrides.is_empty())
        .collect();
    if !overriding.is_empty() {
        let n: usize = overriding.iter().map(|c| c.overrides.len()).sum();
        let first = overriding.first().map(|c| c.address);
        let mut f = Finding::new(
            Stage::Classes,
            "classes.category_override",
            Severity::Medium,
            Confidence::High,
            format!("{} categorías sustituyen {n} métodos de sus clases", overriding.len()),
            "Al cargar, el runtime reemplaza la implementación original: equivale a un swizzling estático.",
        )
        .evidence(overriding.iter().flat_map(|cat| cat.overrides.iter().map(move |m| Evidence::at(cat.address, format!("{m} en {}({})", cat.class_name, cat.name)))).take(60).collect())
        .undo("Compara la implementación de la categoría con la original (ambas IMPs están en la clase y en la categoría).");
        if let Some(a) = first {
            f = f.at(a);
        }
        r.findings.push(f);
    }
    let loads: Vec<Evidence> = o
        .classes
        .iter()
        .filter_map(|k| {
            k.class_methods
                .iter()
                .find(|m| m.name == "load")
                .and_then(|m| m.imp)
                .map(|imp| Evidence::at(imp, format!("+[{} load]", k.name)))
        })
        .chain(o.categories.iter().filter_map(|k| {
            k.class_methods
                .iter()
                .find(|m| m.name == "load")
                .and_then(|m| m.imp)
                .map(|imp| Evidence::at(imp, format!("+[{}({}) load]", k.class_name, k.name)))
        }))
        .collect();
    if !loads.is_empty() {
        r.findings.push(Finding::new(Stage::Classes, "classes.load", Severity::Low, Confidence::High, format!("{} métodos +load", loads.len()), "Se ejecutan al cargar la imagen, antes de main: lugar habitual para hooks y comprobaciones tempranas.").evidence(loads));
    }
    let mut t = Table::new(
        "Clases",
        &[
            "Clase",
            "Superclase",
            "Métodos",
            "Ivars",
            "Protocolos",
            "Notas",
        ],
    );
    let mut sorted: Vec<_> = o.classes.iter().collect();
    sorted.sort_by_key(|k| std::cmp::Reverse(k.method_count()));
    for k in sorted.iter().take(200) {
        let mut notes = Vec::new();
        if k.is_swift {
            notes.push("swift");
        }
        if k.has_load() {
            notes.push("+load");
        }
        if k.has_cxx_structors {
            notes.push("c++");
        }
        t.rows.push(vec![
            Cell::a(&k.name, k.address),
            Cell::t(k.superclass.clone().unwrap_or_default()),
            Cell::t(k.method_count().to_string()),
            Cell::t(k.ivars.len().to_string()),
            Cell::t(k.protocols.join(", ")),
            Cell::t(notes.join(", ")),
        ]);
    }
    if !t.rows.is_empty() {
        r.tables.push(t);
    }
    r
}

// =====================================================================
// 4. Funciones y flujo de control
// =====================================================================

fn functions(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Functions);
    let a = c.an;
    let insns: usize = a.functions.iter().map(|f| f.insn_count).sum();
    let blocks: usize = a.functions.iter().map(|f| f.blocks.len()).sum();
    r.fact("Funciones", a.functions.len());
    r.fact("Instrucciones / bloques", format!("{insns} / {blocks}"));
    if !a.functions.is_empty() {
        r.fact(
            "Tamaño medio",
            format!(
                "{:.0} bytes",
                a.functions.iter().map(|f| f.size() as f64).sum::<f64>() / a.functions.len() as f64
            ),
        );
    }
    r.fact(
        "Cobertura de __text",
        format!(
            "{:.1}% ({} huecos)",
            a.coverage.percent(),
            a.coverage.holes.len()
        ),
    );
    r.fact(
        "Thunks",
        a.functions.iter().filter(|f| f.thunk_to.is_some()).count(),
    );
    r.fact(
        "noreturn",
        a.functions.iter().filter(|f| f.noreturn).count(),
    );
    r.fact(
        "Jump tables (switch)",
        a.functions
            .iter()
            .map(|f| f.jump_tables.len())
            .sum::<usize>(),
    );
    let mut by_src: BTreeMap<String, usize> = BTreeMap::new();
    for f in &a.functions {
        *by_src
            .entry(format!("{:?}", f.source).to_lowercase())
            .or_default() += 1;
    }
    r.fact(
        "Origen de la detección",
        by_src
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(" · "),
    );

    if !a.coverage.holes.is_empty() {
        let bytes: u64 = a.coverage.holes.iter().map(|h| h.1).sum();
        r.findings.push(
            Finding::new(Stage::Functions, "functions.holes", Severity::Medium, Confidence::Medium, format!("{} regiones de código sin analizar ({bytes} bytes)", a.coverage.holes.len()), "Bytes de __text que no pertenecen a ninguna función alcanzable: código muerto, datos embebidos o código solo accesible indirectamente.")
                .evidence(a.coverage.holes.iter().take(15).map(|&(s, n)| Evidence::at(s, format!("{s:#x} (+{n:#x})"))).collect())
                .undo("Inspecciona los huecos con desensamblado lineal (G + dirección) y crea funciones donde haya prólogos."),
        );
    }
    let recovered: Vec<&Function> = a
        .functions
        .iter()
        .filter(|f| {
            matches!(
                f.source,
                FuncSource::Call
                    | FuncSource::TailCall
                    | FuncSource::Prologue
                    | FuncSource::DataPointer
            )
        })
        .collect();
    if !recovered.is_empty() {
        r.findings.push(
            Finding::new(
                Stage::Functions,
                "functions.recovered",
                Severity::Info,
                Confidence::High,
                format!(
                    "{} funciones recuperadas sin símbolo ni function starts",
                    recovered.len()
                ),
                "Detectadas por llamadas, tail calls, punteros en datos o prólogos.",
            )
            .evidence(
                recovered
                    .iter()
                    .take(15)
                    .map(|f| Evidence::at(f.start, format!("{} ({:?})", f.name, f.source)))
                    .collect(),
            ),
        );
    }
    let huge: Vec<&Function> = a
        .functions
        .iter()
        .filter(|f| f.blocks.len() >= 500 || f.insn_count >= 20_000)
        .collect();
    if !huge.is_empty() {
        r.findings.push(Finding::new(Stage::Functions, "functions.huge", Severity::Medium, Confidence::Medium, format!("{} funciones gigantes", huge.len()), "Funciones con ≥500 bloques o ≥20.000 instrucciones: típico de código generado u ofuscado (CFG inflado).").evidence(huge.iter().take(10).map(|f| Evidence::at(f.start, format!("{} — {} bloques, {} instrucciones", f.name, f.blocks.len(), f.insn_count))).collect()));
    }
    let mut biggest: Vec<&Function> = a.functions.iter().collect();
    biggest.sort_by_key(|f| std::cmp::Reverse(f.size()));
    let mut t = Table::new(
        "Funciones más grandes",
        &["Función", "Tamaño", "Bloques", "Llamadas"],
    );
    for f in biggest.iter().take(15) {
        t.rows.push(vec![
            Cell::a(&f.name, f.start),
            Cell::t(f.size().to_string()),
            Cell::t(f.blocks.len().to_string()),
            Cell::t(f.callees.len().to_string()),
        ]);
    }
    r.tables.push(t);
    r
}

// =====================================================================
// 5. Strings y referencias
// =====================================================================

/// Intenta revelar una string cifrada con XOR de un byte.
pub fn xor_reveal(raw: &[u8]) -> Option<(u8, String)> {
    fn score(b: &[u8]) -> u32 {
        let s = String::from_utf8_lossy(b).to_lowercase();
        if b.iter().any(|&c| !(0x20..0x7f).contains(&c)) {
            return 0;
        }
        if let Some((scheme, rest)) = s.split_once("://") {
            let host = rest.split(['/', ':', '?']).next().unwrap_or("");
            let ok_scheme =
                (2..=10).contains(&scheme.len()) && scheme.chars().all(|c| c.is_ascii_lowercase());
            let ok_host = host.len() >= 4
                && host.contains('.')
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
            let ok_rest = rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c));
            return if ok_scheme && ok_host && ok_rest {
                10
            } else {
                0
            };
        }
        let segs: Vec<&str> = s.split('/').collect();
        if s.starts_with('/')
            && segs.len() >= 3
            && segs.iter().skip(1).all(|p| {
                p.len() >= 2
                    && p.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            })
        {
            return 7;
        }
        let tld = [
            ".com", ".net", ".org", ".io", ".app", ".xyz", ".dev", ".me", ".es",
        ]
        .iter()
        .any(|t| s.contains(t));
        if tld
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_/:".contains(c))
        {
            return 7;
        }
        0
    }
    if raw.len() < 6 || score(raw) > 0 {
        return None;
    }
    // Si ya parece texto natural (letras, dígitos, espacios, / . -) no está cifrada.
    let natural = raw
        .iter()
        .filter(|c| c.is_ascii_alphanumeric() || b" /.-_,:;()".contains(c))
        .count();
    if natural as f64 >= raw.len() as f64 * 0.85 {
        return None;
    }
    (1u8..=255).find_map(|k| {
        let d: Vec<u8> = raw.iter().map(|b| b ^ k).collect();
        (score(&d) >= 7).then(|| (k, String::from_utf8_lossy(&d).into_owned()))
    })
}

fn strings(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Strings);
    let all: Vec<&reva_analysis::StringItem> = c.user_strings().collect();
    r.fact("Strings (sin metadatos ObjC)", all.len());
    r.fact(
        "CFStrings",
        all.iter()
            .filter(|s| s.kind == StringKind::CFString)
            .count(),
    );
    r.fact(
        "Selectores ObjC",
        c.an.strings
            .iter()
            .filter(|s| s.kind == StringKind::ObjcMethName)
            .count(),
    );
    let mut by_cat: BTreeMap<StringCategory, Vec<&reva_analysis::StringItem>> = BTreeMap::new();
    for s in &all {
        by_cat.entry(s.category).or_default().push(s);
    }
    let mut t = Table::new("Strings por categoría", &["Categoría", "Nº", "Ejemplos"]);
    for (cat, v) in &by_cat {
        t.rows.push(vec![
            Cell::t(format!("{cat:?}").to_lowercase()),
            Cell::t(v.len().to_string()),
            Cell::t(
                v.iter()
                    .take(4)
                    .map(|s| format!("\"{}\"", short(&s.value, 40)))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        ]);
    }
    r.tables.push(t);

    // Secretos probables
    let secrets: Vec<&&reva_analysis::StringItem> = all
        .iter()
        .filter(|s| {
            matches!(
                s.category,
                StringCategory::Base64 | StringCategory::HighEntropy
            )
        })
        .collect();
    for s in secrets.iter().take(30) {
        let decoded = base64_decode(&s.value)
            .filter(|d| printable_ratio(d) > 0.9)
            .map(|d| String::from_utf8_lossy(&d).into_owned());
        let detail = match &decoded {
            Some(d) if s.value.starts_with("eyJ") => {
                format!("Parece JSON/JWT en base64. Decodificado: {}", short(d, 160))
            }
            Some(d) => format!("Base64 decodificable a texto: {}", short(d, 160)),
            None => format!(
                "Alta entropía ({:.2} bits/carácter): posible clave, token o dato cifrado.",
                s.entropy
            ),
        };
        r.findings.push(
            Finding::new(
                Stage::Strings,
                "strings.secret",
                Severity::Medium,
                Confidence::Medium,
                format!("Posible secreto: \"{}\"", short(&s.value, 48)),
                detail,
            )
            .evidence(vec![c.string_evidence(s)])
            .at(s.address),
        );
    }

    // Strings ocultas: XOR de un byte
    for s in &all {
        if let Some((k, plain)) = xor_reveal(s.value.as_bytes()) {
            r.findings.push(
                Finding::new(Stage::Strings, "strings.xor", Severity::High, Confidence::High, format!("String cifrada con XOR (clave {k:#04x}): \"{}\"", short(&plain, 80)), format!("El texto almacenado \"{}\" es ilegible; descifrado con XOR {k:#04x} da \"{plain}\".", short(&s.value, 60)))
                    .evidence(vec![c.string_evidence(s)])
                    .at(s.address)
                    .undo(format!("Aplica XOR {k:#04x} a los bytes en {:#x}. Busca la rutina que los descifra entre los usuarios de la string (etapa 13).", s.address)),
            );
        }
    }

    // Strings sin referencias directas
    let orphan: Vec<&&reva_analysis::StringItem> = all
        .iter()
        .filter(|s| c.string_users(s).is_empty() && s.kind != StringKind::CFString)
        .collect();
    if !orphan.is_empty() {
        r.findings.push(
            Finding::new(Stage::Strings, "strings.orphan", Severity::Low, Confidence::Low, format!("{} strings sin referencias directas desde código", orphan.len()), "Pueden ser código muerto, datos de librerías o strings accedidas por índice/tabla (técnica para esconderlas).")
                .evidence(orphan.iter().take(15).map(|s| c.string_evidence(s)).collect()),
        );
    }
    // Strings aisladas entre relleno NUL en secciones constantes
    let mut isolated = Vec::new();
    for s in &all {
        if s.kind != StringKind::Data || !c.string_users(s).is_empty() {
            continue;
        }
        let len = s.value.len() as u64;
        let before = c.img.read_bytes(s.address.saturating_sub(16), 16);
        let after = c.img.read_bytes(s.address + len, 17);
        if before.is_some_and(|b| b.iter().all(|&x| x == 0))
            && after.is_some_and(|b| b.iter().all(|&x| x == 0))
        {
            isolated.push(c.string_evidence(s));
        }
    }
    if !isolated.is_empty() {
        r.findings.push(
            Finding::new(Stage::Strings, "strings.isolated", Severity::Medium, Confidence::Low, format!("{} strings aisladas entre relleno NUL", isolated.len()), "Strings propias metidas en huecos de tablas (truco para esconderlas entre datos de librerías).")
                .evidence(isolated)
                .undo("Busca referencias indirectas: base de la tabla + índice (xrefs a la tabla contenedora)."),
        );
    }
    r
}

// =====================================================================
// 6. Grafo de llamadas
// =====================================================================

fn callgraph(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::CallGraph);
    let a = c.an;
    let idx: HashMap<Va, usize> = a
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.start, i))
        .collect();
    let n = a.functions.len();
    let mut out_e: Vec<Vec<usize>> = vec![vec![]; n];
    let mut in_deg = vec![0usize; n];
    for (i, f) in a.functions.iter().enumerate() {
        let mut targets: Vec<usize> = f
            .callees
            .iter()
            .filter_map(|t| idx.get(t).copied())
            .collect();
        targets.sort_unstable();
        targets.dedup();
        for &t in &targets {
            if let Some(d) = in_deg.get_mut(t) {
                *d += 1;
            }
        }
        if let Some(o) = out_e.get_mut(i) {
            *o = targets;
        }
    }
    let edges: usize = out_e.iter().map(Vec::len).sum();
    let roots: Vec<usize> = (0..n)
        .filter(|&i| in_deg.get(i).copied().unwrap_or(0) == 0)
        .collect();
    let leaves = (0..n)
        .filter(|&i| out_e.get(i).is_some_and(Vec::is_empty))
        .count();
    r.fact("Nodos / aristas", format!("{n} / {edges}"));
    r.fact("Raíces (sin llamantes locales)", roots.len());
    r.fact("Hojas (no llaman a nada local)", leaves);

    // Componentes débilmente conexos (union-find)
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while let Some(&px) = p.get(x) {
            if px == x {
                break;
            }
            let gp = p.get(px).copied().unwrap_or(px);
            if let Some(slot) = p.get_mut(x) {
                *slot = gp;
            }
            x = gp;
        }
        x
    }
    for (i, outs) in out_e.iter().enumerate() {
        for &t in outs {
            let (ri, rt) = (find(&mut parent, i), find(&mut parent, t));
            if ri != rt {
                if let Some(s) = parent.get_mut(ri) {
                    *s = rt;
                }
            }
        }
    }
    let mut comps: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        let root = find(&mut parent, i);
        comps.entry(root).or_default().push(i);
    }
    let mut comp_list: Vec<Vec<usize>> = comps.into_values().filter(|v| v.len() > 1).collect();
    comp_list.sort_by_key(|v| std::cmp::Reverse(v.len()));
    r.fact(
        "Subsistemas (componentes con ≥2 funciones)",
        comp_list.len(),
    );

    // Profundidad desde el entry point (BFS)
    if let Some(&e) = c.img.entry.and_then(|e| idx.get(&e)) {
        let mut depth = vec![usize::MAX; n];
        let mut q = VecDeque::new();
        if let Some(d) = depth.get_mut(e) {
            *d = 0;
        }
        q.push_back(e);
        while let Some(x) = q.pop_front() {
            let dx = depth.get(x).copied().unwrap_or(0);
            for &t in out_e.get(x).map(Vec::as_slice).unwrap_or(&[]) {
                if depth.get(t).copied() == Some(usize::MAX) {
                    if let Some(d) = depth.get_mut(t) {
                        *d = dx + 1;
                    }
                    q.push_back(t);
                }
            }
        }
        let reach = depth.iter().filter(|&&d| d != usize::MAX).count();
        let maxd = depth
            .iter()
            .filter(|&&d| d != usize::MAX)
            .max()
            .copied()
            .unwrap_or(0);
        r.fact(
            "Alcanzables desde main",
            format!("{reach} funciones · profundidad máx. {maxd}"),
        );
    }

    // Recursión: SCC (Tarjan iterativo)
    let sccs = tarjan(&out_e);
    let recursive: Vec<&Vec<usize>> = sccs
        .iter()
        .filter(|s| {
            s.len() > 1
                || s.first()
                    .is_some_and(|&x| out_e.get(x).is_some_and(|o| o.contains(&x)))
        })
        .collect();
    r.fact("Ciclos de recursión", recursive.len());
    if !recursive.is_empty() {
        r.findings.push(
            Finding::new(
                Stage::CallGraph,
                "callgraph.recursion",
                Severity::Info,
                Confidence::High,
                format!("{} grupos de funciones recursivas", recursive.len()),
                "Funciones que se llaman a sí mismas directa o indirectamente.",
            )
            .evidence(
                recursive
                    .iter()
                    .take(10)
                    .map(|s| {
                        let names: Vec<String> = s
                            .iter()
                            .take(4)
                            .filter_map(|&i| a.functions.get(i).map(|f| f.name.clone()))
                            .collect();
                        Evidence::at(
                            s.first()
                                .and_then(|&i| a.functions.get(i))
                                .map(|f| f.start)
                                .unwrap_or(0),
                            names.join(" ↔ "),
                        )
                    })
                    .collect(),
            ),
        );
    }

    let name = |i: usize| {
        a.functions
            .get(i)
            .map(|f| (f.name.clone(), f.start))
            .unwrap_or_default()
    };
    let mut fan_in: Vec<usize> = (0..n).collect();
    fan_in.sort_by_key(|&i| std::cmp::Reverse(in_deg.get(i).copied().unwrap_or(0)));
    let mut t = Table::new(
        "Más llamadas (fan-in)",
        &["Función", "Llamantes", "Llama a"],
    );
    for &i in fan_in
        .iter()
        .take(12)
        .filter(|&&i| in_deg.get(i).copied().unwrap_or(0) > 0)
    {
        let (nm, st) = name(i);
        t.rows.push(vec![
            Cell::a(nm, st),
            Cell::t(in_deg.get(i).copied().unwrap_or(0).to_string()),
            Cell::t(out_e.get(i).map(Vec::len).unwrap_or(0).to_string()),
        ]);
    }
    r.tables.push(t);
    let mut fan_out: Vec<usize> = (0..n).collect();
    fan_out.sort_by_key(|&i| std::cmp::Reverse(out_e.get(i).map(Vec::len).unwrap_or(0)));
    let mut t = Table::new(
        "Más llamadoras (fan-out)",
        &["Función", "Llama a", "Llamantes"],
    );
    for &i in fan_out
        .iter()
        .take(12)
        .filter(|&&i| out_e.get(i).is_some_and(|o| !o.is_empty()))
    {
        let (nm, st) = name(i);
        t.rows.push(vec![
            Cell::a(nm, st),
            Cell::t(out_e.get(i).map(Vec::len).unwrap_or(0).to_string()),
            Cell::t(in_deg.get(i).copied().unwrap_or(0).to_string()),
        ]);
    }
    r.tables.push(t);
    let mut t = Table::new("Subsistemas más grandes", &["Funciones", "Ejemplos"]);
    for comp in comp_list.iter().take(10) {
        let names: Vec<String> = comp
            .iter()
            .take(5)
            .filter_map(|&i| a.functions.get(i).map(|f| f.name.clone()))
            .collect();
        t.rows.push(vec![
            Cell::t(comp.len().to_string()),
            Cell::t(names.join(", ")),
        ]);
    }
    if !t.rows.is_empty() {
        r.tables.push(t);
    }

    // Funciones nunca referenciadas (ni llamadas, ni IMP, ni export, ni puntero)
    let exported: HashSet<Va> = c.img.exports.iter().filter_map(|e| e.address).collect();
    let dead: Vec<&Function> = a
        .functions
        .iter()
        .filter(|f| {
            a.xrefs_to(f.start).is_empty()
                && f.objc_method.is_none()
                && !exported.contains(&f.start)
                && Some(f.start) != c.img.entry
        })
        .collect();
    if !dead.is_empty() {
        r.findings.push(Finding::new(Stage::CallGraph, "callgraph.unreferenced", Severity::Low, Confidence::Low, format!("{} funciones sin ninguna referencia", dead.len()), "Ni llamadas, ni IMP ObjC, ni exportadas, ni punteros: código muerto o invocado de forma totalmente dinámica.").evidence(dead.iter().take(15).map(|f| Evidence::at(f.start, f.name.clone())).collect()));
    }
    r
}

fn tarjan(g: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let n = g.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on = vec![false; n];
    let mut stack = Vec::new();
    let mut out = Vec::new();
    let mut next = 0usize;
    for s in 0..n {
        if index.get(s).copied() != Some(usize::MAX) {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(s, 0)];
        while let Some(&mut (v, ref mut ei)) = work.last_mut() {
            if *ei == 0 && index.get(v).copied() == Some(usize::MAX) {
                if let (Some(i), Some(l), Some(o)) =
                    (index.get_mut(v), low.get_mut(v), on.get_mut(v))
                {
                    *i = next;
                    *l = next;
                    *o = true;
                }
                next += 1;
                stack.push(v);
            }
            let succ = g.get(v).and_then(|e| e.get(*ei)).copied();
            match succ {
                Some(w) => {
                    *ei += 1;
                    if index.get(w).copied() == Some(usize::MAX) {
                        work.push((w, 0));
                    } else if on.get(w).copied().unwrap_or(false) {
                        let iw = index.get(w).copied().unwrap_or(0);
                        if let Some(l) = low.get_mut(v) {
                            *l = (*l).min(iw);
                        }
                    }
                }
                None => {
                    work.pop();
                    if let Some(&(p, _)) = work.last() {
                        let lv = low.get(v).copied().unwrap_or(0);
                        if let Some(l) = low.get_mut(p) {
                            *l = (*l).min(lv);
                        }
                    }
                    if low.get(v) == index.get(v) {
                        let mut comp = Vec::new();
                        while let Some(x) = stack.pop() {
                            if let Some(o) = on.get_mut(x) {
                                *o = false;
                            }
                            comp.push(x);
                            if x == v {
                                break;
                            }
                        }
                        out.push(comp);
                    }
                }
            }
        }
    }
    out
}

// =====================================================================
// 7. Puntos de entrada
// =====================================================================

fn entrypoints(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::EntryPoints);
    let a = c.an;
    let mut t = Table::new(
        "Puntos de entrada",
        &["Tipo", "Función", "Cuándo se ejecuta"],
    );
    let mut journey_roots: Vec<(String, Va)> = Vec::new();
    if let Some(e) = c.img.entry {
        t.rows.push(vec![
            Cell::t("LC_MAIN"),
            Cell::a(a.describe(e), e),
            Cell::t("al arrancar el proceso"),
        ]);
        journey_roots.push(("main".into(), e));
    }
    for f in a
        .functions
        .iter()
        .filter(|f| f.source == FuncSource::InitFunc)
    {
        t.rows.push(vec![
            Cell::t("constructor (__mod_init_func / __init_offsets)"),
            Cell::a(&f.name, f.start),
            Cell::t("al cargar la imagen, antes de main"),
        ]);
        journey_roots.push(("constructor".into(), f.start));
    }
    for k in &c.objc.classes {
        if let Some(imp) = k
            .class_methods
            .iter()
            .find(|m| m.name == "load")
            .and_then(|m| m.imp)
        {
            t.rows.push(vec![
                Cell::t("+load"),
                Cell::a(format!("+[{} load]", k.name), imp),
                Cell::t("al registrar la clase, antes de main"),
            ]);
            journey_roots.push(("+load".into(), imp));
        }
        if let Some(imp) = k
            .class_methods
            .iter()
            .find(|m| m.name == "initialize")
            .and_then(|m| m.imp)
        {
            t.rows.push(vec![
                Cell::t("+initialize"),
                Cell::a(format!("+[{} initialize]", k.name), imp),
                Cell::t("primer mensaje a la clase"),
            ]);
        }
    }
    for k in &c.objc.categories {
        if let Some(imp) = k
            .class_methods
            .iter()
            .find(|m| m.name == "load")
            .and_then(|m| m.imp)
        {
            t.rows.push(vec![
                Cell::t("+load (categoría)"),
                Cell::a(format!("+[{}({}) load]", k.class_name, k.name), imp),
                Cell::t("al cargar la imagen"),
            ]);
            journey_roots.push(("+load".into(), imp));
        }
    }
    for s in c.img.sections().filter(|s| s.sectname == "__mod_term_func") {
        let p = c.img.ptr_size();
        for i in 0..c.img.readable_len(s.addr, s.size) / p {
            if let Some(f) = c.img.ptr(s.addr + i * p).addr() {
                t.rows.push(vec![
                    Cell::t("destructor (__mod_term_func)"),
                    Cell::a(a.describe(f), f),
                    Cell::t("al terminar"),
                ]);
            }
        }
    }
    let atexit = c.api_sites(&["__cxa_atexit", "atexit"]);
    for s in &atexit {
        t.rows.push(vec![
            Cell::t("atexit"),
            Cell::a(&s.desc, s.at),
            Cell::t("registra un destructor"),
        ]);
    }
    if c.img.header.filetype == reva_macho::header::FileType::Dylib {
        let n = c
            .img
            .exports
            .iter()
            .filter(|e| e.address.is_some_and(|x| a.function(x).is_some()))
            .count();
        r.fact("Funciones exportadas (API de la dylib)", n);
    }
    // Callbacks: funciones referenciadas desde datos (no metadatos ObjC)
    let callbacks: Vec<&Function> = a
        .functions
        .iter()
        .filter(|f| {
            f.objc_method.is_none()
                && a.xrefs_to(f.start).iter().any(|x| {
                    x.kind == XrefKind::DataPtr
                        && c.img
                            .section_containing(x.from)
                            .is_some_and(|s| !s.sectname.starts_with("__objc"))
                })
        })
        .collect();
    for f in callbacks.iter().take(30) {
        t.rows.push(vec![
            Cell::t("callback (puntero en datos)"),
            Cell::a(&f.name, f.start),
            Cell::t("invocado indirectamente"),
        ]);
    }
    let delegates = [
        "application:didFinishLaunchingWithOptions:",
        "applicationDidBecomeActive:",
        "scene:willConnectToSession:options:",
        "viewDidLoad",
        "observeValueForKeyPath:ofObject:change:context:",
    ];
    for sel in delegates {
        for (label, imp) in c.implements(sel) {
            t.rows.push(vec![
                Cell::t("delegate / ciclo de vida"),
                Cell::a(label, imp),
                Cell::t("lo invoca el sistema"),
            ]);
        }
    }
    r.fact("Puntos de entrada", t.rows.len());
    r.tables.push(t);

    // Secuencia de arranque (2 niveles desde cada raíz)
    let mut j = Table::new(
        "Secuencia de arranque (journey)",
        &["Origen", "Función", "Llama a (nivel 1 → 2)"],
    );
    for (kind, root) in journey_roots.iter().take(20) {
        let Some(f) = a.function(*root) else { continue };
        let lvl1: Vec<String> = f
            .callees
            .iter()
            .map(|&x| {
                let n1 = a.describe(x);
                let sub: Vec<String> = a
                    .function(x)
                    .map(|g| g.callees.iter().take(4).map(|&y| a.describe(y)).collect())
                    .unwrap_or_default();
                if sub.is_empty() {
                    n1
                } else {
                    format!("{n1} → [{}]", sub.join(", "))
                }
            })
            .take(10)
            .collect();
        j.rows.push(vec![
            Cell::t(kind.clone()),
            Cell::a(&f.name, f.start),
            Cell::t(lvl1.join(" · ")),
        ]);
    }
    if !j.rows.is_empty() {
        r.tables.push(j);
    }
    let early = journey_roots.iter().filter(|(k, _)| k != "main").count();
    if early > 0 {
        r.findings.push(Finding::new(Stage::EntryPoints, "entry.early", Severity::Low, Confidence::High, format!("{early} rutinas se ejecutan antes de main"), "Constructores y +load: aquí suelen ir hooks, anti-debug y comprobaciones de integridad.").evidence(journey_roots.iter().filter(|(k, _)| k != "main").map(|(k, va)| Evidence::at(*va, format!("{k}: {}", a.describe(*va)))).collect()));
    }
    r
}

// =====================================================================
// 8. Recursos y assets
// =====================================================================

const MAGICS: &[(&[u8], &str)] = &[
    (b"\x89PNG\r\n\x1a\n", "imagen PNG"),
    (b"\xff\xd8\xff", "imagen JPEG"),
    (b"GIF89a", "imagen GIF"),
    (b"%PDF-", "documento PDF"),
    (b"PK\x03\x04", "archivo ZIP"),
    (b"bplist00", "plist binario"),
    (b"<?xml", "XML / plist"),
    (b"SQLite format 3\0", "base de datos SQLite"),
    (b"\xcf\xfa\xed\xfe", "Mach-O 64 embebido"),
    (b"\x1f\x8b\x08", "datos gzip"),
    (b"\x7fELF", "binario ELF embebido"),
    (b"dex\n", "DEX de Android"),
    (b"-----BEGIN ", "bloque PEM"),
];

fn resources(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Resources);
    if let Some(s) = c.img.section("__TEXT", "__info_plist") {
        if let Some(b) = c.img.read_bytes(s.addr, c.img.readable_len(s.addr, s.size)) {
            let xml = String::from_utf8_lossy(b);
            let keys = plist_keys(&xml);
            let mut t = Table::new("Info.plist embebido", &["Clave", "Valor"]);
            for (k, v) in &keys {
                t.rows.push(vec![Cell::t(k), Cell::t(v)]);
            }
            r.fact("Info.plist embebido", format!("{} claves", keys.len()));
            r.tables.push(t);
        }
    } else {
        r.fact(
            "Info.plist embebido",
            "no (en una app está en el bundle, junto al ejecutable)",
        );
    }
    // Ficheros embebidos por magic
    let mut found = Vec::new();
    let secs: Vec<_> = c
        .img
        .sections()
        .filter(|s| !s.is_zerofill() && !s.has_code() && s.sectname != "__cstring")
        .cloned()
        .collect();
    for s in secs {
        let len = c.img.readable_len(s.addr, s.size);
        let Some(bytes) = c.img.read_bytes(s.addr, len) else {
            continue;
        };
        for (magic, what) in MAGICS {
            for p in memchr::memmem::find_iter(bytes, magic) {
                found.push((s.addr + p as u64, *what, s.full_name()));
                if found.len() > 200 {
                    break;
                }
            }
        }
    }
    found.sort();
    let mut t = Table::new(
        "Ficheros/datos embebidos",
        &["Dirección", "Tipo", "Sección", "Usado en"],
    );
    for (addr, what, sec) in &found {
        let users: Vec<String> =
            c.an.xrefs_to(*addr)
                .iter()
                .filter(|x| x.kind != XrefKind::DataPtr)
                .take(3)
                .map(|x| c.an.describe(x.from))
                .collect();
        t.rows.push(vec![
            Cell::a(format!("{addr:#x}"), *addr),
            Cell::t(*what),
            Cell::t(sec),
            Cell::t(users.join(", ")),
        ]);
    }
    if !found.is_empty() {
        r.findings.push(
            Finding::new(
                Stage::Resources,
                "resources.embedded",
                Severity::Info,
                Confidence::High,
                format!("{} ficheros o bloques embebidos en el binario", found.len()),
                "Datos con cabecera de fichero conocida dentro de secciones de datos.",
            )
            .evidence(
                found
                    .iter()
                    .take(15)
                    .map(|(a, w, s)| Evidence::at(*a, format!("{w} en {s}")))
                    .collect(),
            ),
        );
        r.tables.push(t);
    }
    // Blobs base64
    let mut blobs = Table::new(
        "Blobs base64 decodificados",
        &["String", "Decodificado", "Usado en"],
    );
    for s in c
        .user_strings()
        .filter(|s| s.category == StringCategory::Base64)
    {
        if let Some(d) = base64_decode(&s.value) {
            let txt = if printable_ratio(&d) > 0.9 {
                short(&String::from_utf8_lossy(&d), 160)
            } else {
                format!(
                    "{} bytes binarios: {}",
                    d.len(),
                    hex(d.get(..16).unwrap_or(&d))
                )
            };
            let users: Vec<String> = c
                .string_users(s)
                .iter()
                .take(3)
                .map(|&u| c.an.describe(u))
                .collect();
            blobs.rows.push(vec![
                Cell::a(short(&s.value, 40), s.address),
                Cell::t(txt),
                Cell::t(users.join(", ")),
            ]);
        }
    }
    if !blobs.rows.is_empty() {
        r.tables.push(blobs);
    }
    // Recursos referenciados por nombre
    let exts = [
        ".png",
        ".jpg",
        ".json",
        ".plist",
        ".bundle",
        ".storyboardc",
        ".nib",
        ".car",
        ".mp3",
        ".ttf",
        ".otf",
        ".js",
        ".html",
        ".mobileprovision",
        ".dylib",
        ".framework",
    ];
    let mut t = Table::new(
        "Recursos referenciados desde el código",
        &["Recurso", "Usado en"],
    );
    for s in c.user_strings() {
        let l = s.value.to_lowercase();
        if exts
            .iter()
            .any(|e| l.ends_with(e) || l.contains(&format!("{e}/")))
            && s.value.len() < 200
        {
            let users: Vec<String> = c
                .string_users(s)
                .iter()
                .take(3)
                .map(|&u| c.an.describe(u))
                .collect();
            t.rows.push(vec![
                Cell::a(&s.value, s.address),
                Cell::t(users.join(", ")),
            ]);
        }
    }
    r.fact("Recursos referenciados", t.rows.len());
    if !t.rows.is_empty() {
        r.tables.push(t);
    }
    r
}

// =====================================================================
// 9. Criptografía y secretos
// =====================================================================

const CRYPTO_APIS: &[(&str, &str)] = &[
    ("CCCrypt", "CommonCrypto · cifrado simétrico"),
    ("CCCryptorCreate", "CommonCrypto · cifrado simétrico"),
    (
        "CCCryptorCreateWithMode",
        "CommonCrypto · cifrado simétrico",
    ),
    ("CCHmac", "CommonCrypto · HMAC"),
    ("CC_MD5", "CommonCrypto · MD5 (débil)"),
    ("CC_SHA1", "CommonCrypto · SHA-1 (débil)"),
    ("CC_SHA256", "CommonCrypto · SHA-256"),
    ("CC_SHA512", "CommonCrypto · SHA-512"),
    ("CCKeyDerivationPBKDF", "CommonCrypto · PBKDF2"),
    ("CCRandomGenerateBytes", "CommonCrypto · aleatorio"),
    ("SecRandomCopyBytes", "Security · aleatorio"),
    ("SecKeyCreateWithData", "Security · importa clave"),
    ("SecKeyCreateRandomKey", "Security · genera clave"),
    ("SecKeyCreateSignature", "Security · firma"),
    ("SecKeyVerifySignature", "Security · verificación de firma"),
    ("SecKeyRawVerify", "Security · verificación de firma"),
    ("SecKeyCreateEncryptedData", "Security · cifrado asimétrico"),
    (
        "SecKeyCreateDecryptedData",
        "Security · descifrado asimétrico",
    ),
    ("EVP_EncryptInit_ex", "OpenSSL · cifrado"),
    ("EVP_DecryptInit_ex", "OpenSSL · descifrado"),
    ("EVP_DigestInit_ex", "OpenSSL · hash"),
    ("AES_set_encrypt_key", "OpenSSL · AES"),
    ("RSA_public_decrypt", "OpenSSL · RSA"),
    ("PEM_read_bio_PUBKEY", "OpenSSL · carga clave pública"),
    ("crypto_secretbox_easy", "libsodium · cifrado"),
    (
        "crypto_sign_verify_detached",
        "libsodium · verificación de firma",
    ),
    ("crypto_box_easy", "libsodium · cifrado asimétrico"),
];

fn crypto_stage(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Crypto);
    let a = c.an;
    // Constantes
    let consts = crypto::scan(c.img);
    let mut algos: BTreeSet<&str> = BTreeSet::new();
    for (algo, what, addr) in &consts {
        algos.insert(algo);
        let users: Vec<Evidence> = a
            .xrefs_to(*addr)
            .iter()
            .filter(|x| x.kind != XrefKind::DataPtr)
            .take(5)
            .map(|x| Evidence::at(x.from, format!("usada en {}", a.describe(x.from))))
            .collect();
        let mut ev = vec![Evidence::at(
            *addr,
            format!(
                "{algo}: {what} en {}",
                c.img
                    .section_containing(*addr)
                    .map(|s| s.full_name())
                    .unwrap_or_default()
            ),
        )];
        ev.extend(users);
        r.findings.push(Finding::new(Stage::Crypto, "crypto.constant", Severity::Info, Confidence::High, format!("{algo}: {what}"), "Constantes del algoritmo presentes en el binario: implementación propia o librería estática.").evidence(ev).at(*addr));
    }
    // APIs
    let names: Vec<&str> = CRYPTO_APIS.iter().map(|(n, _)| *n).collect();
    let sites = c.api_sites(&names);
    let mut t = Table::new(
        "APIs criptográficas usadas",
        &["API", "Qué es", "Llamada desde"],
    );
    for s in &sites {
        let what = CRYPTO_APIS
            .iter()
            .find(|(n, _)| *n == s.api)
            .map(|(_, w)| *w)
            .unwrap_or("");
        t.rows
            .push(vec![Cell::t(&s.api), Cell::t(what), Cell::a(&s.desc, s.at)]);
        if what.contains("débil") {
            r.findings.push(
                Finding::new(
                    Stage::Crypto,
                    "crypto.weak_hash",
                    Severity::Low,
                    Confidence::High,
                    format!("Hash débil: {}", s.api),
                    "MD5/SHA-1 no son resistentes a colisiones.",
                )
                .evidence(vec![s.evidence()]),
            );
        }
        if s.api == "CCCrypt" {
            // CCCrypt(op, alg, options, key, keyLength, iv, …): x0, x1, x2, x4
            let k = c.const_args(s.at, &[0, 1, 2, 4]);
            let op = match k.get(&0) {
                Some(0) => "cifrar",
                Some(1) => "descifrar",
                _ => "?",
            };
            let alg = match k.get(&1) {
                Some(0) => "AES",
                Some(1) => "DES",
                Some(2) => "3DES",
                Some(3) => "CAST",
                Some(4) => "RC4",
                Some(5) => "RC2",
                Some(6) => "Blowfish",
                _ => "?",
            };
            let opts = k.get(&2).copied().unwrap_or(0);
            let mode = if opts & 2 != 0 { "ECB" } else { "CBC" };
            let pad = if opts & 1 != 0 { " + PKCS7" } else { "" };
            let keylen = k
                .get(&4)
                .map(|v| {
                    format!(
                        ", clave de {v} bytes{}",
                        if alg == "AES" {
                            format!(" (AES-{})", v * 8)
                        } else {
                            String::new()
                        }
                    )
                })
                .unwrap_or_default();
            let sev = if mode == "ECB" || matches!(alg, "DES" | "RC4" | "RC2") {
                Severity::Medium
            } else {
                Severity::Info
            };
            r.findings.push(
                Finding::new(
                    Stage::Crypto,
                    "crypto.scheme",
                    sev,
                    Confidence::Medium,
                    format!("CCCrypt: {op} con {alg}-{mode}{pad}{keylen}"),
                    "Parámetros constantes leídos de los registros justo antes de la llamada.",
                )
                .evidence(vec![s.evidence()]),
            );
        }
    }
    r.fact("Llamadas a APIs criptográficas", sites.len());
    if !t.rows.is_empty() {
        r.tables.push(t);
    }
    let crypto_funcs: HashSet<Va> = sites
        .iter()
        .filter_map(|s| a.function_containing(s.at).map(|f| f.start))
        .collect();

    // Material de claves: datos de alta entropía referenciados desde funciones que usan cripto
    let sym_addrs: Vec<Va> = {
        let mut v: Vec<Va> = c
            .img
            .symbols
            .iter()
            .filter(|s| s.address != 0)
            .map(|s| s.address)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let known: HashSet<Va> = consts.iter().map(|x| x.2).collect();
    let mut seen = HashSet::new();
    for f in a
        .functions
        .iter()
        .filter(|f| crypto_funcs.contains(&f.start))
    {
        for x in a.xrefs_from_range(f.start, f.end) {
            if !matches!(x.kind, XrefKind::AddrOf | XrefKind::Read)
                || known.contains(&x.to)
                || a.string_at(x.to).is_some()
                || !seen.insert(x.to)
            {
                continue;
            }
            let Some(sec) = c.img.section_containing(x.to) else {
                continue;
            };
            if sec.has_code() || !(sec.sectname.contains("const") || sec.sectname == "__data") {
                continue;
            }
            // Tamaño: hasta el siguiente símbolo (si lo hay), si no 32.
            let next = sym_addrs.iter().find(|&&s| s > x.to).copied();
            let size = next.map(|n| (n - x.to).min(64)).unwrap_or(32);
            let Some(bytes) = c.img.read_bytes(x.to, size) else {
                continue;
            };
            let e = entropy(bytes);
            let plausible = matches!(size, 16 | 24 | 32) && e >= (size as f64).log2() * 0.85;
            if plausible {
                let name = a
                    .name(x.to)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{:#x}", x.to));
                let kind = if size == 16 && name.to_lowercase().contains("iv") {
                    "IV/nonce"
                } else {
                    "clave"
                };
                r.findings.push(
                    Finding::new(Stage::Crypto, "crypto.key", Severity::High, Confidence::Medium, format!("Posible {kind} embebida: {name} ({size} bytes)"), format!("Datos de alta entropía ({e:.2} bits/byte) usados por {} junto a APIs criptográficas.", f.name))
                        .evidence(vec![Evidence::at(x.to, hex(bytes)), Evidence::at(x.from, format!("referenciada en {}", a.describe(x.from)))])
                        .at(x.to),
                );
            }
        }
    }
    // PEM / claves en texto
    for s in c.user_strings() {
        if s.value.contains("-----BEGIN") {
            let private = s.value.contains("PRIVATE");
            r.findings.push(
                Finding::new(
                    Stage::Crypto,
                    "crypto.pem",
                    if private {
                        Severity::High
                    } else {
                        Severity::Medium
                    },
                    Confidence::High,
                    if private {
                        "Clave PRIVADA embebida (PEM)"
                    } else {
                        "Clave pública/certificado embebido (PEM)"
                    },
                    "Material criptográfico en texto dentro del binario.",
                )
                .evidence(vec![c.string_evidence(s)])
                .at(s.address),
            );
        }
    }
    for l in detect_libs(c).iter().filter(|l| l.kind.contains("cripto")) {
        r.fact(
            &format!("Librería {}", l.name),
            l.version.clone().unwrap_or_else(|| "detectada".into()),
        );
    }
    r.fact(
        "Algoritmos por constantes",
        if algos.is_empty() {
            "ninguno".into()
        } else {
            algos.into_iter().collect::<Vec<_>>().join(", ")
        },
    );
    r
}

// =====================================================================
// 10. Red y endpoints
// =====================================================================

fn network(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Network);
    let a = c.an;
    let mut endpoints = Table::new("Mapa de endpoints", &["Endpoint", "Tipo", "Usado en"]);
    let mut domains: BTreeSet<String> = BTreeSet::new();
    let mut cleartext = Vec::new();
    for s in c.user_strings() {
        let users: Vec<String> = c
            .string_users(s)
            .iter()
            .take(3)
            .map(|&u| a.describe(u))
            .collect();
        let lower = s.value.to_lowercase();
        let mut push = |val: String, kind: &str| {
            endpoints.rows.push(vec![
                Cell::a(val, s.address),
                Cell::t(kind),
                Cell::t(users.join(", ")),
            ])
        };
        if matches!(s.category, StringCategory::Url) {
            for tok in s.value.split_whitespace().filter(|t| t.contains("://")) {
                let kind = if tok.starts_with("wss://") || tok.starts_with("ws://") {
                    "WebSocket"
                } else if tok.starts_with("http://") {
                    "HTTP (sin TLS)"
                } else {
                    "URL"
                };
                if tok.starts_with("http://")
                    && !tok.contains("localhost")
                    && !tok.contains("127.0.0.1")
                    && !tok.contains("apple.com/DTDs")
                {
                    cleartext.push(c.string_evidence(s));
                }
                if let Some(host) = tok
                    .split("://")
                    .nth(1)
                    .and_then(|r| r.split(['/', ':', '?']).next())
                {
                    domains.insert(host.to_string());
                }
                push(tok.to_string(), kind);
            }
        } else if matches!(s.category, StringCategory::Domain) {
            domains.insert(s.value.split('/').next().unwrap_or(&s.value).to_string());
            push(s.value.clone(), "dominio");
        }
        for ip in find_ipv4(&s.value) {
            if !lower.contains("version") {
                push(ip, "IP");
            }
        }
    }
    r.fact("Endpoints", endpoints.rows.len());
    r.fact(
        "Dominios",
        domains.iter().cloned().collect::<Vec<_>>().join(", "),
    );
    if !endpoints.rows.is_empty() {
        r.tables.push(endpoints);
    }
    if !cleartext.is_empty() {
        r.findings.push(
            Finding::new(
                Stage::Network,
                "network.cleartext",
                Severity::Low,
                Confidence::Medium,
                format!("{} URLs http:// sin cifrar", cleartext.len()),
                "Tráfico en claro si se usan (y ATS lo permite).",
            )
            .evidence(cleartext),
        );
    }

    // Librerías / APIs de red
    let mut libs: Vec<(&str, Vec<Site>)> = vec![
        (
            "NSURLSession",
            c.msg_sites(
                &[
                    "dataTaskWithRequest:completionHandler:",
                    "dataTaskWithURL:completionHandler:",
                    "dataTaskWithRequest:",
                    "uploadTaskWithRequest:fromData:completionHandler:",
                    "downloadTaskWithURL:completionHandler:",
                    "sessionWithConfiguration:delegate:delegateQueue:",
                    "sharedSession",
                ],
                &["NSURLSession"],
            ),
        ),
        (
            "NSURLConnection",
            c.msg_sites(
                &[
                    "sendSynchronousRequest:returningResponse:error:",
                    "sendAsynchronousRequest:queue:completionHandler:",
                    "connectionWithRequest:delegate:",
                ],
                &["NSURLConnection"],
            ),
        ),
        (
            "CFNetwork",
            c.api_sites(&[
                "CFStreamCreatePairWithSocketToHost",
                "CFHTTPMessageCreateRequest",
                "CFReadStreamOpen",
                "CFURLCreateWithString",
            ]),
        ),
        (
            "Sockets BSD",
            c.api_sites(&[
                "socket",
                "connect",
                "send",
                "recv",
                "sendto",
                "recvfrom",
                "getaddrinfo",
                "gethostbyname",
            ]),
        ),
        (
            "libcurl",
            c.api_sites(&["curl_easy_init", "curl_easy_setopt", "curl_easy_perform"]),
        ),
        (
            "Network.framework",
            c.api_sites(&[
                "nw_connection_create",
                "nw_connection_start",
                "nw_parameters_create_secure_tcp",
            ]),
        ),
        (
            "WebSocket",
            c.msg_sites(
                &["webSocketTaskWithURL:", "webSocketTaskWithRequest:"],
                &["NSURLSessionWebSocketTask", "SRWebSocket"],
            ),
        ),
    ];
    let mut t = Table::new("Librerías / APIs de red", &["Librería", "Uso", "Desde"]);
    for (name, sites) in &mut libs {
        if sites.is_empty() {
            continue;
        }
        let owners = c.owners(sites);
        t.rows.push(vec![
            Cell::t(*name),
            Cell::t(format!("{} llamadas", sites.len())),
            Cell::t(owners.join(", ")),
        ]);
    }
    r.fact(
        "Pila de red",
        t.rows
            .iter()
            .filter_map(|row| row.first().map(|x| x.text.clone()))
            .collect::<Vec<_>>()
            .join(", "),
    );
    if !t.rows.is_empty() {
        r.tables.push(t);
    }

    // Protocolo: métodos, cabeceras, content-types, user-agents
    let mut p = Table::new("Protocolo (HTTP)", &["Tipo", "Valor", "Usado en"]);
    let methods = ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD"];
    let headers = [
        "Content-Type",
        "Authorization",
        "User-Agent",
        "Accept",
        "Cookie",
        "Accept-Language",
        "If-None-Match",
    ];
    for s in c.user_strings() {
        let v = s.value.as_str();
        let kind = if methods.contains(&v) {
            Some("método")
        } else if headers.contains(&v) || (v.starts_with("X-") && v.len() < 40 && !v.contains(' '))
        {
            Some("cabecera")
        } else if (v.starts_with("application/")
            || v.starts_with("text/")
            || v.starts_with("multipart/"))
            && v.len() < 60
        {
            Some("content-type")
        } else if v.contains("CFNetwork")
            || v.contains("Mozilla/")
            || (v.contains('/') && v.contains("(iPhone"))
        {
            Some("user-agent")
        } else {
            None
        };
        if let Some(k) = kind {
            let users: Vec<String> = c
                .string_users(s)
                .iter()
                .take(3)
                .map(|&u| a.describe(u))
                .collect();
            p.rows.push(vec![
                Cell::t(k),
                Cell::a(v, s.address),
                Cell::t(users.join(", ")),
            ]);
        }
    }
    if !p.rows.is_empty() {
        r.tables.push(p);
    }

    // TLS pinning
    let trust = c.api_sites(&[
        "SecTrustEvaluate",
        "SecTrustEvaluateWithError",
        "SecTrustEvaluateAsync",
    ]);
    let keys = c.api_sites(&[
        "SecTrustCopyKey",
        "SecTrustCopyPublicKey",
        "SecCertificateCopyData",
        "SecTrustGetCertificateAtIndex",
        "SecTrustCopyCertificateChain",
        "SecCertificateCopyKey",
    ]);
    let challenge = c.implements("URLSession:didReceiveChallenge:completionHandler:");
    let pins: Vec<&reva_analysis::StringItem> = c
        .user_strings()
        .filter(|s| {
            s.value.starts_with("sha256/")
                || s.value.contains("TrustKit")
                || s.value.contains("AFSecurityPolicy")
        })
        .collect();
    let signals = usize::from(!trust.is_empty())
        + usize::from(!keys.is_empty())
        + usize::from(!challenge.is_empty())
        + usize::from(!pins.is_empty());
    if signals >= 2 {
        let mut ev: Vec<Evidence> = challenge
            .iter()
            .map(|(l, imp)| Evidence::at(*imp, format!("implementa {l}")))
            .collect();
        ev.extend(trust.iter().chain(keys.iter()).take(8).map(Site::evidence));
        ev.extend(pins.iter().take(5).map(|s| c.string_evidence(s)));
        r.findings.push(
            Finding::new(Stage::Network, "network.pinning", Severity::Medium, if signals >= 3 { Confidence::High } else { Confidence::Medium }, "TLS pinning probable", format!("{signals} señales: evaluación de confianza, extracción de clave/certificado, delegado de challenge y/o pins."))
                .evidence(ev)
                .undo("Para analizar el tráfico en un entorno propio: localiza la comparación tras SecTrust* (ver evidencias) y comprueba qué clave/hash se espera."),
        );
    }
    // NetworkExtension
    let ne: Vec<&reva_analysis::StringItem> = c
        .user_strings()
        .filter(|s| {
            [
                "NEVPNManager",
                "NEPacketTunnelProvider",
                "NEDNSProxyProvider",
                "NETunnelProviderManager",
            ]
            .iter()
            .any(|n| s.value.contains(n))
        })
        .collect();
    if !ne.is_empty()
        || c.objc.classes.iter().any(|k| {
            k.superclass
                .as_deref()
                .is_some_and(|s| s.starts_with("NE") && s.ends_with("Provider"))
        })
    {
        r.findings.push(
            Finding::new(
                Stage::Network,
                "network.extension",
                Severity::Medium,
                Confidence::Medium,
                "Usa NetworkExtension (VPN/DNS/túnel)",
                "El binario gestiona túneles o proxys de red.",
            )
            .evidence(ne.iter().map(|s| c.string_evidence(s)).collect()),
        );
    }
    // ATS (si hay Info.plist embebido)
    if let Some(s) = c.img.section("__TEXT", "__info_plist") {
        if let Some(b) = c.img.read_bytes(s.addr, c.img.readable_len(s.addr, s.size)) {
            if plist_keys(&String::from_utf8_lossy(b))
                .iter()
                .any(|(k, v)| k == "NSAllowsArbitraryLoads" && v == "true")
            {
                r.findings.push(
                    Finding::new(
                        Stage::Network,
                        "network.ats",
                        Severity::Medium,
                        Confidence::High,
                        "ATS desactivado (NSAllowsArbitraryLoads)",
                        "La app permite conexiones HTTP sin cifrar a cualquier dominio.",
                    )
                    .at(s.addr),
                );
            }
        }
    }
    r
}

// =====================================================================
// 11. Persistencia
// =====================================================================

fn persistence(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Persistence);
    let a = c.an;
    let mut t = Table::new(
        "Qué se guarda y dónde",
        &["Mecanismo", "Operación", "Desde"],
    );
    let add = |mech: &str, sites: &[Site], t: &mut Table| {
        for s in sites {
            t.rows
                .push(vec![Cell::t(mech), Cell::t(&s.api), Cell::a(&s.desc, s.at)]);
        }
    };
    let keychain = c.api_sites(&[
        "SecItemAdd",
        "SecItemUpdate",
        "SecItemDelete",
        "SecItemCopyMatching",
    ]);
    add("Keychain", &keychain, &mut t);
    let defaults = c.msg_sites(
        &[
            "standardUserDefaults",
            "setObject:forKey:",
            "objectForKey:",
            "setBool:forKey:",
            "boolForKey:",
            "setInteger:forKey:",
            "integerForKey:",
            "stringForKey:",
            "removeObjectForKey:",
            "initWithSuiteName:",
        ],
        &["NSUserDefaults"],
    );
    add("NSUserDefaults", &defaults, &mut t);
    let sqlite = c.api_sites(&[
        "sqlite3_open",
        "sqlite3_open_v2",
        "sqlite3_exec",
        "sqlite3_prepare_v2",
        "sqlite3_key",
    ]);
    add("SQLite", &sqlite, &mut t);
    let archive = c.msg_sites(
        &[
            "archivedDataWithRootObject:requiringSecureCoding:error:",
            "archivedDataWithRootObject:",
            "unarchivedObjectOfClass:fromData:error:",
            "unarchiveObjectWithData:",
            "unarchiveObjectWithFile:",
            "archiveRootObject:toFile:",
        ],
        &["NSKeyedArchiver", "NSKeyedUnarchiver"],
    );
    add("NSKeyedArchiver", &archive, &mut t);
    let files = c.msg_sites(
        &[
            "writeToFile:atomically:",
            "writeToURL:atomically:",
            "createFileAtPath:contents:attributes:",
            "contentsAtPath:",
            "removeItemAtPath:error:",
            "writeToFile:atomically:encoding:error:",
        ],
        &["NSFileManager"],
    );
    add("Ficheros (Foundation)", &files, &mut t);
    let posix = c.api_sites(&["fopen", "open", "fwrite", "write", "unlink"]);
    add("Ficheros (POSIX)", &posix, &mut t);
    let coredata = c.msg_sites(
        &[
            "persistentContainerWithName:",
            "save:",
            "executeFetchRequest:error:",
        ],
        &["NSPersistentContainer", "NSManagedObjectContext"],
    );
    add("Core Data", &coredata, &mut t);
    r.fact("Operaciones de persistencia", t.rows.len());
    if !t.rows.is_empty() {
        r.tables.push(t);
    }
    // Atributos del keychain importados como datos (_kSecAttrAccessible…)
    let data_imports: Vec<String> = match &c.img.chained {
        Some(ch) => ch.imports.iter().map(|i| i.name.clone()).collect(),
        None => c.img.binds.iter().map(|b| b.symbol.clone()).collect(),
    };
    let ksec: BTreeSet<&str> = data_imports
        .iter()
        .map(|s| bare(s))
        .filter(|s| s.starts_with("kSec"))
        .collect();
    if !ksec.is_empty() {
        r.fact(
            "Atributos de keychain",
            ksec.iter().copied().collect::<Vec<_>>().join(", "),
        );
        let weak: Vec<&&str> = ksec
            .iter()
            .filter(|s| s.contains("AccessibleAlways"))
            .collect();
        if !weak.is_empty() {
            r.findings.push(
                Finding::new(
                    Stage::Persistence,
                    "persistence.keychain_always",
                    Severity::Medium,
                    Confidence::High,
                    "Keychain con accesibilidad 'Always'",
                    "Los elementos son legibles con el dispositivo bloqueado (protección débil).",
                )
                .evidence(weak.iter().map(|s| Evidence::text(**s)).collect()),
            );
        }
    }
    if !keychain.is_empty() {
        r.findings.push(
            Finding::new(
                Stage::Persistence,
                "persistence.keychain",
                Severity::Info,
                Confidence::High,
                format!("Usa el Keychain ({} llamadas)", keychain.len()),
                format!("Desde: {}", c.owners(&keychain).join(", ")),
            )
            .evidence(keychain.iter().map(Site::evidence).collect()),
        );
    }
    // Claves de NSUserDefaults: CFStrings usadas en las mismas funciones
    let def_funcs: HashSet<Va> = defaults
        .iter()
        .filter_map(|s| a.function_containing(s.at).map(|f| f.start))
        .collect();
    let mut keys = Vec::new();
    for s in c.user_strings().filter(|s| s.kind == StringKind::CFString) {
        let users = c.string_users(s);
        if users.iter().any(|&u| {
            a.function_containing(u)
                .is_some_and(|f| def_funcs.contains(&f.start))
        }) {
            keys.push(s);
        }
    }
    if !keys.is_empty() {
        let sensitive: Vec<&&reva_analysis::StringItem> = keys
            .iter()
            .filter(|s| {
                [
                    "password", "passwd", "token", "secret", "pin", "session", "key",
                ]
                .iter()
                .any(|k| s.value.to_lowercase().contains(k))
            })
            .collect();
        let mut kt = Table::new(
            "Claves de NSUserDefaults (probables)",
            &["Clave", "Usada en"],
        );
        for s in &keys {
            kt.rows.push(vec![
                Cell::a(&s.value, s.address),
                Cell::t(
                    c.string_users(s)
                        .iter()
                        .take(2)
                        .map(|&u| a.describe(u))
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
            ]);
        }
        r.tables.push(kt);
        if !sensitive.is_empty() {
            r.findings.push(
                Finding::new(
                    Stage::Persistence,
                    "persistence.defaults_sensitive",
                    Severity::Medium,
                    Confidence::Low,
                    "Posibles datos sensibles en NSUserDefaults",
                    "NSUserDefaults se guarda en un plist sin cifrar en el contenedor de la app.",
                )
                .evidence(sensitive.iter().map(|s| c.string_evidence(s)).collect()),
            );
        }
    }
    // Rutas de ficheros
    let mut paths = Table::new("Rutas y ficheros referenciados", &["Ruta", "Usada en"]);
    for s in c.user_strings() {
        let l = s.value.to_lowercase();
        let hit = [
            ".sqlite",
            ".db",
            ".plist",
            ".realm",
            ".json",
            ".log",
            ".bin",
            ".dat",
            ".cache",
            "/documents",
            "/library/",
            "/caches",
            "/tmp/",
        ]
        .iter()
        .any(|e| l.contains(e));
        if hit && s.value.len() < 200 && !l.contains("://") {
            paths.rows.push(vec![
                Cell::a(&s.value, s.address),
                Cell::t(
                    c.string_users(s)
                        .iter()
                        .take(3)
                        .map(|&u| a.describe(u))
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
            ]);
        }
    }
    if !paths.rows.is_empty() {
        r.tables.push(paths);
    }
    r
}

// =====================================================================
// 12. Alteraciones de control
// =====================================================================

const SYSCALLS: &[(u64, &str)] = &[
    (1, "exit"),
    (5, "open"),
    (20, "getpid"),
    (26, "ptrace"),
    (33, "access"),
    (39, "getppid"),
    (169, "csops"),
    (202, "sysctl"),
    (338, "stat64"),
    (340, "lstat64"),
];

fn control(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::ControlFlow);
    let a = c.an;
    let groups: &[(&str, &str, Severity, &[&str], &str)] = &[
        ("control.swizzle", "Swizzling / sustitución de métodos", Severity::Medium, &["method_exchangeImplementations", "method_setImplementation", "class_replaceMethod", "class_addMethod", "imp_implementationWithBlock"], "Cambia en tiempo de ejecución qué código responde a un selector."),
        ("control.dynamic_load", "Carga y búsqueda dinámica de código", Severity::Low, &["dlopen", "dlsym", "NSClassFromString", "objc_getClass", "objc_lookUpClass", "NSSelectorFromString", "sel_registerName", "objc_getMetaClass"], "Símbolos y clases resueltos por nombre en tiempo de ejecución (no aparecen como imports normales)."),
        ("control.image_enum", "Enumeración de imágenes cargadas (detección de inyección)", Severity::Medium, &["_dyld_image_count", "_dyld_get_image_name", "_dyld_get_image_header", "_dyld_register_func_for_add_image", "dladdr"], "Recorre las librerías cargadas: típico para detectar tweaks/Frida o verificar integridad."),
        ("control.memprotect", "Cambio de permisos de memoria (parcheo en runtime)", Severity::Medium, &["mprotect", "vm_protect", "mach_vm_protect", "vm_allocate", "mach_vm_allocate"], "Permite escribir código en memoria o crear zonas ejecutables."),
        ("control.antidebug", "Interrogación del sistema / anti-debug", Severity::High, &["ptrace", "sysctl", "sysctlbyname", "task_info", "getppid", "isatty", "ioctl", "csops", "task_get_exception_ports"], "Comprueba si hay un depurador (P_TRACED, puertos de excepción, ptrace)."),
        ("control.mach_ports", "Inspección de puertos Mach", Severity::Medium, &["mach_port_names", "mach_port_type", "task_for_pid", "task_threads", "thread_get_state"], "Inspección de bajo nivel del propio proceso o de otros."),
        ("control.spawn", "Creación de procesos", Severity::Medium, &["fork", "vfork", "posix_spawn", "system", "execve"], "En iOS no está permitido en apps: suele ser una comprobación de jailbreak."),
    ];
    let mut t = Table::new(
        "APIs de alteración de control",
        &["Grupo", "API", "Desde", "Vía"],
    );
    for (id, title, sev, apis, detail) in groups {
        let sites = c.api_sites(apis);
        if sites.is_empty() {
            continue;
        }
        for s in &sites {
            t.rows.push(vec![
                Cell::t(*title),
                Cell::t(&s.api),
                Cell::a(&s.desc, s.at),
                Cell::t(s.via),
            ]);
        }
        let mut f = Finding::new(
            Stage::ControlFlow,
            id,
            *sev,
            Confidence::High,
            format!("{title} ({} usos)", sites.len()),
            format!("{detail} En: {}.", c.owners(&sites).join(", ")),
        )
        .evidence(sites.iter().take(12).map(Site::evidence).collect());
        if *id == "control.antidebug" {
            let deny: Vec<&Site> = sites
                .iter()
                .filter(|s| s.api == "ptrace" && c.const_args(s.at, &[0]).get(&0) == Some(&31))
                .collect();
            if !deny.is_empty() {
                f.title = format!(
                    "Anti-debug: ptrace(PT_DENY_ATTACH) + {} comprobaciones",
                    sites.len()
                );
            }
            f = f.undo("Para depurar tu propio binario: salta o neutraliza las llamadas listadas (breakpoint en el sitio y retorno 0).");
        }
        if *id == "control.dynamic_load" {
            let via_dlsym: Vec<&Site> = sites.iter().filter(|s| s.via == "dlsym").collect();
            if !via_dlsym.is_empty() {
                f.detail.push_str(" Algunos símbolos se resuelven por nombre con dlsym para no aparecer como imports.");
            }
        }
        r.findings.push(f);
    }
    // Símbolos sensibles resueltos con dlsym (no son imports)
    let sensitive = [
        "ptrace",
        "sysctl",
        "task_for_pid",
        "MSHookFunction",
        "MSHookMessageEx",
        "frida_agent_main",
        "dlopen",
        "csops",
        "fork",
    ];
    let dl: Vec<Site> = c
        .api_sites(&sensitive)
        .into_iter()
        .filter(|s| s.via == "dlsym")
        .collect();
    if !dl.is_empty() {
        r.findings.push(
            Finding::new(Stage::ControlFlow, "control.hidden_imports", Severity::High, Confidence::High, format!("{} APIs sensibles resueltas con dlsym", dl.len()), "Se buscan por nombre en tiempo de ejecución para esconderlas de la tabla de imports.")
                .evidence(dl.iter().map(Site::evidence).collect())
                .undo("Pon un breakpoint en dlsym (o lee los argumentos x1 en estos sitios) para ver qué se resuelve."),
        );
    }
    // Syscalls inline (svc)
    let mut svcs = Vec::new();
    for f in &a.functions {
        for b in &f.blocks {
            let mut pc = b.start;
            while pc < b.end {
                if let Some(w) = c.img.read_u32(pc) {
                    if w & 0xffe0_001f == 0xd400_0001 {
                        let num = c.const_args(pc, &[16]).get(&16).copied();
                        let name = num
                            .and_then(|n| SYSCALLS.iter().find(|(x, _)| *x == n).map(|(_, s)| *s))
                            .unwrap_or("?");
                        svcs.push(Evidence::at(
                            pc,
                            format!(
                                "svc en {} — syscall {} ({name})",
                                a.describe(pc),
                                num.map(|n| n.to_string()).unwrap_or_else(|| "?".into())
                            ),
                        ));
                    }
                }
                pc += 4;
            }
        }
    }
    if !svcs.is_empty() {
        r.findings.push(
            Finding::new(Stage::ControlFlow, "control.inline_syscall", Severity::High, Confidence::High, format!("{} syscalls inline (svc #0x80)", svcs.len()), "Llamadas directas al kernel sin pasar por libSystem: evitan hooks y breakpoints en las funciones de librería.")
                .evidence(svcs)
                .undo("Pon el breakpoint en la propia instrucción svc (no en la función de librería) o emula la función."),
        );
    }
    // Detección de jailbreak / instrumentación
    let jb_needles = [
        "/Applications/Cydia.app",
        "/Applications/Sileo.app",
        "/Applications/Zebra.app",
        "/bin/bash",
        "/usr/sbin/sshd",
        "/etc/apt",
        "/private/var/lib/apt",
        "/var/jb",
        "cydia://",
        "sileo://",
        "MobileSubstrate",
        "/usr/lib/libsubstrate",
        "ellekit",
        "libhooker",
        "checkra1n",
        "unc0ver",
        "palera1n",
        "Dopamine",
        "/.bootstrapped",
        "/var/binpack",
    ];
    let inst_needles = [
        "frida",
        "FridaGadget",
        "gum-js-loop",
        "cynject",
        "libcycript",
        "MSHookFunction",
        "substitute",
        "SSLKillSwitch",
        "Liberty",
        "Shadow",
        "flyjb",
    ];
    let mut jb = Vec::new();
    let mut inst = Vec::new();
    for s in c.user_strings() {
        if jb_needles.iter().any(|n| s.value.contains(n)) {
            jb.push(c.string_evidence(s));
        } else if inst_needles
            .iter()
            .any(|n| s.value.to_lowercase().contains(&n.to_lowercase()))
        {
            inst.push(c.string_evidence(s));
        }
    }
    if !jb.is_empty() {
        r.findings.push(Finding::new(Stage::ControlFlow, "control.jailbreak", Severity::High, Confidence::High, format!("Detección de jailbreak ({} indicadores)", jb.len()), "Comprueba rutas, esquemas URL o librerías típicas de dispositivos con jailbreak.").evidence(jb).undo("Las comprobaciones están en las funciones que usan estas strings (ver evidencias)."));
    }
    if !inst.is_empty() {
        r.findings.push(
            Finding::new(
                Stage::ControlFlow,
                "control.instrumentation",
                Severity::High,
                Confidence::High,
                format!(
                    "Detección de instrumentación/hooking ({} indicadores)",
                    inst.len()
                ),
                "Busca Frida, Substrate u otras herramientas de hooking.",
            )
            .evidence(inst),
        );
    }
    // exit/abort en lugares inusuales
    let exits: Vec<Site> = c
        .api_sites(&["exit", "_exit", "abort"])
        .into_iter()
        .filter(|s| {
            a.function_containing(s.at)
                .is_some_and(|f| Some(f.start) != c.img.entry)
        })
        .collect();
    if !exits.is_empty() {
        r.findings.push(Finding::new(Stage::ControlFlow, "control.exit", Severity::Low, Confidence::Medium, format!("{} salidas forzadas (exit/abort) fuera de main", exits.len()), "Terminar el proceso desde lógica interna es típico de comprobaciones de seguridad que fallan.").evidence(exits.iter().map(Site::evidence).collect()));
    }
    // performSelector / NSInvocation
    let dyn_inv = c.msg_sites(
        &[
            "performSelector:",
            "performSelector:withObject:",
            "performSelector:withObject:withObject:",
            "invokeWithTarget:",
            "invocationWithMethodSignature:",
        ],
        &["NSInvocation"],
    );
    if !dyn_inv.is_empty() {
        r.findings.push(
            Finding::new(
                Stage::ControlFlow,
                "control.dynamic_invoke",
                Severity::Low,
                Confidence::High,
                format!("Invocación dinámica ({} usos)", dyn_inv.len()),
                "performSelector:/NSInvocation: el método llamado se decide en runtime.",
            )
            .evidence(dyn_inv.iter().map(Site::evidence).collect()),
        );
    }
    if !t.rows.is_empty() {
        r.tables.push(t);
    }
    r
}

// =====================================================================
// 13. Detección de ofuscación
// =====================================================================

fn preds(f: &Function) -> HashMap<Va, Vec<Va>> {
    let mut p: HashMap<Va, Vec<Va>> = HashMap::new();
    for b in &f.blocks {
        for &s in &b.succs {
            p.entry(s).or_default().push(b.start);
        }
    }
    p
}

fn is_eor(w: u32) -> bool {
    // EOR (registro desplazado) y EOR (inmediato), 32/64 bits.
    w & 0x7f20_0000 == 0x4a00_0000 || w & 0x7f80_0000 == 0x5200_0000
}

/// Funciones con un bucle que carga, hace XOR y guarda: rutina de descifrado probable.
pub fn xor_loops(c: &Ctx) -> Vec<(Va, usize)> {
    let mut out = Vec::new();
    for f in &c.an.functions {
        // Bucles: arista hacia un bloque anterior (latch → cabecera).
        let mut loops: Vec<(Va, Va)> = Vec::new();
        for b in &f.blocks {
            for &s in &b.succs {
                if s <= b.start {
                    loops.push((s, b.end));
                }
            }
        }
        let mut hit = 0usize;
        for (head, end) in loops {
            let (mut eor, mut ld, mut st) = (0, 0, 0);
            let mut pc = head;
            while pc < end {
                if let Some(w) = c.img.read_u32(pc) {
                    if is_eor(w) {
                        eor += 1;
                    }
                    // Clase load/store (op0 x1x0): bit 22 = L en todas las formas de un registro y de pares.
                    if w & 0x0a00_0000 == 0x0800_0000 {
                        if w >> 22 & 1 == 1 {
                            ld += 1;
                        } else {
                            st += 1;
                        }
                    }
                }
                pc += 4;
            }
            if eor > 0 && ld > 0 && st > 0 {
                hit += eor;
            }
        }
        if hit > 0 {
            out.push((f.start, hit));
        }
    }
    out
}

const STANDARD_SECTIONS: &[&str] = &[
    "__text",
    "__stubs",
    "__auth_stubs",
    "__objc_methlist",
    "__objc_selrefs_",
    "__stub_helper",
    "__objc_stubs",
    "__cstring",
    "__const",
    "__objc_methname",
    "__objc_classname",
    "__objc_methtype",
    "__unwind_info",
    "__eh_frame",
    "__gcc_except_tab",
    "__oslogstring",
    "__swift5_typeref",
    "__swift5_reflstr",
    "__swift5_fieldmd",
    "__swift5_types",
    "__swift5_protos",
    "__swift5_proto",
    "__swift5_capture",
    "__swift5_assocty",
    "__swift5_builtin",
    "__swift5_mpenum",
    "__swift5_entry",
    "__info_plist",
    "__ustring",
    "__literal4",
    "__literal8",
    "__literal16",
    "__got",
    "__auth_got",
    "__la_symbol_ptr",
    "__nl_symbol_ptr",
    "__mod_init_func",
    "__mod_term_func",
    "__init_offsets",
    "__cfstring",
    "__objc_classlist",
    "__objc_catlist",
    "__objc_catlist2",
    "__objc_nlclslist",
    "__objc_nlcatlist",
    "__objc_protolist",
    "__objc_imageinfo",
    "__objc_const",
    "__objc_selrefs",
    "__objc_protorefs",
    "__objc_classrefs",
    "__objc_superrefs",
    "__objc_ivar",
    "__objc_data",
    "__objc_arrayobj",
    "__objc_dictobj",
    "__objc_intobj",
    "__objc_floatobj",
    "__objc_doubleobj",
    "__objc_arraydata",
    "__data",
    "__bss",
    "__common",
    "__thread_vars",
    "__thread_data",
    "__thread_bss",
    "__crash_info",
    "__swift_hooks",
    "__const_cfstring",
    "__auth_ptr",
    "__llvm_prf_cnts",
    "__llvm_prf_data",
    "__llvm_prf_names",
    "__llvm_covmap",
    "__dof_",
    "__interpose",
];

fn obfuscation(c: &Ctx) -> StageResult {
    let mut r = StageResult::new(Stage::Obfuscation);
    let a = c.an;
    let mut techniques = 0usize;

    // 1–2. Control-flow flattening y VM
    for f in &a.functions {
        if f.blocks.len() < 8 {
            continue;
        }
        let p = preds(f);
        let Some((disp, ps)) = p.iter().max_by_key(|(_, v)| v.len()) else {
            continue;
        };
        let back = ps.iter().filter(|&&x| x >= *disp).count();
        let jt = f
            .jump_tables
            .iter()
            .map(|j| j.targets.len())
            .max()
            .unwrap_or(0);
        let ratio = ps.len() as f64 / f.blocks.len() as f64;
        if ps.len() >= 6 && back >= 4 && ratio >= 0.3 {
            techniques += 1;
            let vm = jt >= 24;
            let (id, title, undo) = if vm {
                ("obfuscation.vm", format!("Intérprete / VM ofuscadora en {}", f.name), "Extrae la tabla de handlers (jump table) y emula el bucle de dispatch para traducir el bytecode.")
            } else {
                ("obfuscation.cff", format!("Control-flow flattening en {}", f.name), "Sigue la variable de estado: para cada bloque, calcula el siguiente estado (constante) y reconstruye las aristas directas; la emulación (iteración 8) lo automatiza.")
            };
            r.findings.push(
                Finding::new(Stage::Obfuscation, id, Severity::High, if ps.len() >= 8 { Confidence::High } else { Confidence::Medium }, title, format!("Bloque despachador {disp:#x} con {} predecesores ({back} vuelven atrás) de {} bloques{}.", ps.len(), f.blocks.len(), if jt > 0 { format!("; switch de {jt} estados") } else { String::new() }))
                    .at(*disp)
                    .evidence(vec![Evidence::at(f.start, format!("función {} ({} bloques)", f.name, f.blocks.len())), Evidence::at(*disp, format!("despachador ← {} bloques", ps.len()))])
                    .undo(undo),
            );
        }
        if f.blocks.len() >= 1000 {
            techniques += 1;
            r.findings.push(Finding::new(Stage::Obfuscation, "obfuscation.cfg_inflation", Severity::High, Confidence::Medium, format!("CFG inflado en {} ({} bloques)", f.name, f.blocks.len()), "Miles de bloques en una función: diseñado para saturar la vista de grafo de IDA/Ghidra.").at(f.start).undo("Usa la vista lineal y el exportador por función; elimina bloques muertos con el detector de predicados opacos."));
        }
    }

    // 3. Rutinas de descifrado XOR
    let xl = xor_loops(c);
    if !xl.is_empty() {
        techniques += 1;
        let mut ev = Vec::new();
        let known: HashSet<&str> = a.strings.iter().map(|s| s.value.as_str()).collect();
        let mut revealed = 0usize;
        for (fva, n) in &xl {
            ev.push(Evidence::at(
                *fva,
                format!(
                    "{} — bucle con {n} EOR + carga + guardado",
                    a.describe(*fva)
                ),
            ));
            // Llamadas directas y, en ELF, las que pasan por la PLT del propio símbolo.
            let plt: Vec<Va> = a
                .stubs
                .iter()
                .filter(|s| s.got.and_then(|g| c.img.ptr(g).addr()) == Some(*fva))
                .map(|s| s.address)
                .collect();
            let sites: Vec<&reva_analysis::Xref> = std::iter::once(*fva)
                .chain(plt)
                .flat_map(|t| a.xrefs_to(t).iter())
                .filter(|x| x.kind.is_code())
                .take(6)
                .collect();
            for x in sites {
                // Emula la llamada real (argumentos tal y como los prepara el llamante,
                // búferes en pila incluidos) y busca texto nuevo en lo escrito.
                let opt = reva_emu::Options {
                    max_steps: 300_000,
                    trace_len: 0,
                    follow_calls: true,
                };
                let Some(er) = reva_emu::emulate_call_site(c.img, a, x.from, &opt) else {
                    ev.push(Evidence::at(
                        x.from,
                        format!("llamada desde {}", a.describe(x.from)),
                    ));
                    continue;
                };
                let found: Vec<&String> = er
                    .strings
                    .iter()
                    .map(|(_, s)| s)
                    .filter(|s| s.len() >= 6 && !known.contains(s.as_str()))
                    .collect();
                if found.is_empty() {
                    ev.push(Evidence::at(
                        x.from,
                        format!("llamada desde {}", a.describe(x.from)),
                    ));
                } else {
                    revealed += found.len();
                    for s in found.into_iter().take(4) {
                        ev.push(Evidence::at(
                            x.from,
                            format!(
                                "emulado desde {} → \"{}\"",
                                a.describe(x.from),
                                short(s, 120)
                            ),
                        ));
                    }
                }
            }
        }
        if revealed > 0 {
            r.fact("Strings descifradas por emulación", revealed);
        }
        r.findings.push(
            Finding::new(Stage::Obfuscation, "obfuscation.xor_routine", Severity::Medium, Confidence::Medium, format!("{} rutinas de descifrado XOR", xl.len()), "Bucles que leen bytes, aplican XOR y los escriben: descifrado de strings o datos en tiempo de ejecución.")
                .evidence(ev)
                .undo("Mira qué datos reciben (argumentos en los sitios de llamada) y aplica la misma clave; la etapa 5 ya intenta XOR de un byte automáticamente."),
        );
    }

    // 4. Predicados opacos (registro constante en cbz/cbnz/tbz)
    let mut opaque = Vec::new();
    for f in &a.functions {
        for b in &f.blocks {
            if b.kind != BlockEnd::CondJump {
                continue;
            }
            let last = b.end.saturating_sub(4);
            let Some(w) = c.img.read_u32(last) else {
                continue;
            };
            let is_cb = w & 0x7e00_0000 == 0x3400_0000;
            let is_tb = w & 0x7e00_0000 == 0x3600_0000;
            if !(is_cb || is_tb) {
                continue;
            }
            let reg = (w & 0x1f) as u8;
            // ¿El registro se fijó con un inmediato en este mismo bloque?
            let mut pc = b.start;
            let mut val: Option<u64> = None;
            while pc < last {
                if let Some(x) = c.img.read_u32(pc) {
                    let s = decode(pc, x);
                    match s.op {
                        Op::MovImm { rd, imm } if rd == reg => val = Some(imm),
                        _ if s.defs.contains(reg) => val = None,
                        _ => {}
                    }
                }
                pc += 4;
            }
            if let Some(v) = val {
                let taken = if is_cb {
                    let nz = w >> 24 & 1 == 1;
                    (v == 0) != nz
                } else {
                    let bit = ((w >> 19) & 0x1f) | ((w >> 31) << 5);
                    let nz = w >> 24 & 1 == 1;
                    ((v >> bit) & 1 == 1) == nz
                };
                opaque.push(Evidence::at(
                    last,
                    format!(
                        "{}: x{reg}={v:#x} → el salto {} se toma",
                        a.describe(last),
                        if taken { "SIEMPRE" } else { "NUNCA" }
                    ),
                ));
            }
        }
    }
    if !opaque.is_empty() {
        techniques += 1;
        r.findings.push(Finding::new(Stage::Obfuscation, "obfuscation.opaque", Severity::Medium, Confidence::High, format!("{} predicados opacos", opaque.len()), "Saltos condicionales sobre registros constantes: una rama es código muerto puesto para confundir.").evidence(opaque).undo("Sustituye el salto por incondicional (o elimina la rama muerta) al leer el código."));
    }

    // 7. udf en mitad de funciones
    let mut udf = Vec::new();
    for f in &a.functions {
        for b in f.blocks.iter().filter(|b| b.kind == BlockEnd::Trap) {
            let at = b.end.saturating_sub(4);
            if let Some(w) = c.img.read_u32(at) {
                if w & 0xffff_0000 == 0 && (w != 0 || b.end < f.end) {
                    udf.push(Evidence::at(
                        at,
                        format!("udf #{:#x} en {}", w & 0xffff, a.describe(at)),
                    ));
                }
            }
        }
    }
    if !udf.is_empty() {
        techniques += 1;
        r.findings.push(Finding::new(Stage::Obfuscation, "obfuscation.udf", Severity::Medium, Confidence::Medium, format!("{} instrucciones udf dentro de funciones", udf.len()), "Instrucciones inválidas en medio de código vivo: rompen el desensamblado lineal o esconden datos/claves entre el código.").evidence(udf).undo("Trata esos bytes como datos y sigue el flujo real (los saltos los esquivan)."));
    }

    // 8. Cadenas de thunks
    let single: HashMap<Va, Va> = a
        .functions
        .iter()
        .filter(|f| {
            f.insn_count == 1
                && f.blocks.len() == 1
                && f.blocks
                    .first()
                    .is_some_and(|b| b.kind == BlockEnd::TailCall)
        })
        .filter_map(|f| {
            c.img
                .read_u32(f.start)
                .and_then(|w| decode(f.start, w).flow.target())
                .map(|t| (f.start, t))
        })
        .collect();
    let mut chains = Vec::new();
    for f in a.functions.iter().filter(|f| single.contains_key(&f.start)) {
        let mut len = 0;
        let mut cur = f.start;
        let mut seen = HashSet::new();
        while let Some(&n) = single.get(&cur) {
            if !seen.insert(cur) || len > 32 {
                break;
            }
            len += 1;
            cur = n;
        }
        if len >= 2 {
            chains.push(Evidence::at(
                f.start,
                format!("{} → … ({len} saltos) → {}", f.name, a.describe(cur)),
            ));
        }
    }
    if !chains.is_empty() {
        techniques += 1;
        r.findings.push(
            Finding::new(
                Stage::Obfuscation,
                "obfuscation.thunk_chains",
                Severity::Low,
                Confidence::High,
                format!("{} cadenas de thunks", chains.len()),
                "Funciones que solo saltan a otra que solo salta…: ocultan el destino real.",
            )
            .evidence(chains)
            .undo("Reva ya resuelve cada cadena hasta la implementación final (columna thunk→)."),
        );
    }

    // 6. Confusión de símbolos
    let mut conf = Vec::new();
    for st in &a.stubs {
        if let Some(g) = st.got {
            if let Ptr::Addr { va, .. } = c.img.ptr(g) {
                // En ELF la PLT de un símbolo propio exportado es normal (interposición).
                let same = a.name(va).is_some_and(|n| n == st.name);
                if va != 0 && !same && c.img.section_containing(va).is_some() {
                    conf.push(Evidence::at(
                        st.address,
                        format!(
                            "stub {} apunta a código local {va:#x} ({})",
                            st.name,
                            a.describe(va)
                        ),
                    ));
                }
            }
        }
    }
    let import_like = [
        "_objc_msgSend",
        "_dlsym",
        "_dlopen",
        "_ptrace",
        "_sysctl",
        "_SecItemCopyMatching",
        "_CCCrypt",
    ];
    for s in c.img.symbols.iter().filter(|s| {
        matches!(s.kind, SymbolKind::Local | SymbolKind::External)
            && import_like.contains(&s.name.as_str())
    }) {
        conf.push(Evidence::at(
            s.address,
            format!("símbolo local con nombre de API del sistema: {}", s.name),
        ));
    }
    if !conf.is_empty() {
        techniques += 1;
        r.findings.push(Finding::new(Stage::Obfuscation, "obfuscation.symbol_confusion", Severity::High, Confidence::Medium, "Confusión de símbolos", "Stubs o símbolos con nombre de API del sistema que en realidad apuntan a código propio: engaña al decompilador.").evidence(conf).undo("Ignora el nombre: sigue la dirección real del destino (evidencias)."));
    }

    // 9–10. Secciones custom y tablas de punteros mezclados
    let fixup_locs: Vec<Va> = match &c.img.chained {
        Some(ch) => ch.fixups.iter().map(|f| f.location).collect(),
        None => c.img.binds.iter().map(|b| b.location).collect(),
    };
    let mut ct = Table::new(
        "Secciones no estándar",
        &["Sección", "Tamaño", "Entropía", "Punteros", "Otros datos"],
    );
    for s in c.img.sections() {
        if STANDARD_SECTIONS.contains(&s.sectname.as_str())
            || s.segname == "__LINKEDIT"
            || (c.img.format != reva_macho::Format::MachO && !s.sectname.starts_with("__"))
        {
            continue;
        }
        let len = c.img.readable_len(s.addr, s.size);
        let bytes = c.img.read_bytes(s.addr, len).unwrap_or(&[]);
        let e = entropy(bytes);
        let p = c.img.ptr_size();
        let slots = len / p;
        let ptrs = fixup_locs
            .iter()
            .filter(|&&l| l >= s.addr && l < s.addr + len)
            .count() as u64;
        let ptrs = if c.img.chained.is_none() && ptrs == 0 {
            (0..slots)
                .filter(|i| {
                    c.img
                        .ptr(s.addr + i * p)
                        .addr()
                        .is_some_and(|t| c.img.section_containing(t).is_some())
                })
                .count() as u64
        } else {
            ptrs
        };
        let other = slots.saturating_sub(ptrs);
        ct.rows.push(vec![
            Cell::a(s.full_name(), s.addr),
            Cell::t(s.size.to_string()),
            Cell::t(format!("{e:.2}")),
            Cell::t(ptrs.to_string()),
            Cell::t(other.to_string()),
        ]);
        if ptrs > 0 && other > 0 && !s.has_code() {
            techniques += 1;
            r.findings.push(Finding::new(Stage::Obfuscation, "obfuscation.interleaved", Severity::Medium, Confidence::Medium, format!("Tabla de punteros mezclados con datos en {}", s.full_name()), format!("{ptrs} punteros y {other} valores no-puntero intercalados en una sección propia: suele ser una tabla cifrada/indexada (p. ej. punteros XOR o índices de strings).")).at(s.addr).undo("Exporta la sección y prueba a descifrar las entradas no-puntero (XOR con constantes de las funciones que la leen)."));
        } else {
            r.findings.push(
                Finding::new(
                    Stage::Obfuscation,
                    "obfuscation.custom_section",
                    Severity::Low,
                    Confidence::High,
                    format!("Sección no estándar {}", s.full_name()),
                    format!("{} bytes, entropía {e:.2} bits/byte.", s.size),
                )
                .at(s.addr),
            );
        }
        if len >= 1024 && e >= 7.5 && !s.has_code() {
            techniques += 1;
            r.findings.push(
                Finding::new(
                    Stage::Obfuscation,
                    "obfuscation.packed",
                    Severity::High,
                    Confidence::Medium,
                    format!("Datos cifrados/comprimidos en {}", s.full_name()),
                    format!("Entropía {e:.2} bits/byte en {len} bytes."),
                )
                .at(s.addr),
            );
        }
    }
    if !ct.rows.is_empty() {
        r.tables.push(ct);
    }
    // 5. Strings en tablas de librerías → etapa 5 (strings.isolated); aquí se resume.
    r.fact("Técnicas de ofuscación detectadas", techniques);
    r
}

// =====================================================================
// 14. Informe consolidado + puntuación
// =====================================================================

pub fn consolidate(c: &Ctx, results: &[StageResult]) -> (Vec<String>, Score, StageResult) {
    let mut r = StageResult::new(Stage::Report);
    let all: Vec<&Finding> = results.iter().flat_map(|s| s.findings.iter()).collect();
    let has = |id: &str| {
        all.iter()
            .any(|f| f.id == id || f.id.starts_with(&format!("{id}.")))
    };
    let count = |id: &str| all.iter().filter(|f| f.id == id).count();
    let a = c.an;

    // Puntuación de protección
    let mut reasons: Vec<(String, f32)> = Vec::new();
    let mut add = |cond: bool, why: &str, pts: f32| {
        if cond {
            reasons.push((why.to_string(), pts));
        }
    };
    add(has("format.encrypted"), "binario cifrado (FairPlay)", 2.0);
    add(has("symbols.stripped"), "sin símbolos (stripped)", 1.0);
    add(has("control.antidebug"), "anti-debug (ptrace/sysctl)", 1.5);
    add(has("control.inline_syscall"), "syscalls inline (svc)", 1.0);
    add(
        has("control.hidden_imports"),
        "APIs sensibles ocultas tras dlsym",
        0.5,
    );
    add(has("control.jailbreak"), "detección de jailbreak", 1.0);
    add(
        has("control.instrumentation"),
        "detección de Frida/hooking",
        0.5,
    );
    add(
        has("control.image_enum"),
        "comprobación de imágenes cargadas",
        0.5,
    );
    add(has("obfuscation.cff"), "control-flow flattening", 1.5);
    add(has("obfuscation.vm"), "VM ofuscadora", 2.5);
    add(has("obfuscation.cfg_inflation"), "CFG inflado", 1.0);
    add(
        has("obfuscation.xor_routine") || has("strings.xor"),
        "strings/datos cifrados con XOR",
        1.0,
    );
    add(has("obfuscation.opaque"), "predicados opacos", 0.5);
    add(
        has("obfuscation.symbol_confusion"),
        "confusión de símbolos",
        0.5,
    );
    add(
        has("obfuscation.interleaved") || has("obfuscation.packed"),
        "tablas/datos cifrados",
        0.5,
    );
    add(has("network.pinning"), "TLS pinning", 1.0);
    let value = (1.0 + reasons.iter().map(|r| r.1).sum::<f32>()).min(10.0);
    let score = Score { value, reasons };

    // Resumen ejecutivo (5 puntos)
    let platform = c
        .img
        .build
        .as_ref()
        .map(|b| format!("{} {}", b.platform, b.minos))
        .unwrap_or_else(|| match c.img.format {
            reva_macho::Format::Pe => "Windows".into(),
            reva_macho::Format::Elf => "Linux/Android".into(),
            reva_macho::Format::MachO => "plataforma desconocida".into(),
        });
    let mut summary = Vec::new();
    summary.push(format!(
        "Qué es: {} {} para {platform}; {} funciones, {} clases ObjC y {} strings{}.",
        c.img.type_label(),
        c.img.arch(),
        a.functions.len(),
        c.objc.classes.len(),
        c.user_strings().count(),
        if c.img.is_encrypted() {
            " — CIFRADO"
        } else {
            ""
        }
    ));
    let libs = detect_libs(c);
    let mut big: Vec<_> = c.objc.classes.iter().collect();
    big.sort_by_key(|k| std::cmp::Reverse(k.method_count()));
    summary.push(format!(
        "Arquitectura: clases principales {}; librerías detectadas: {}.",
        big.iter()
            .take(4)
            .map(|k| format!("{} ({} métodos)", k.name, k.method_count()))
            .collect::<Vec<_>>()
            .join(", "),
        if libs.is_empty() {
            "ninguna".into()
        } else {
            libs.iter()
                .map(|l| {
                    format!(
                        "{}{}",
                        l.name,
                        l.version
                            .as_ref()
                            .map(|v| format!(" {v}"))
                            .unwrap_or_default()
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        }
    ));
    let net = results.iter().find(|s| s.stage == Stage::Network);
    let n_end = net
        .and_then(|s| s.tables.iter().find(|t| t.title == "Mapa de endpoints"))
        .map(|t| t.rows.len())
        .unwrap_or(0);
    let stack = net
        .and_then(|s| s.facts.iter().find(|(k, _)| k == "Pila de red"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    summary.push(format!(
        "Red: {n_end} endpoints{}{}.",
        if stack.is_empty() {
            String::new()
        } else {
            format!(" vía {stack}")
        },
        if has("network.pinning") {
            "; con TLS pinning"
        } else {
            ""
        }
    ));
    let algos = results
        .iter()
        .find(|s| s.stage == Stage::Crypto)
        .and_then(|s| {
            s.facts
                .iter()
                .find(|(k, _)| k == "Algoritmos por constantes")
        })
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    summary.push(format!(
        "Cripto y datos: algoritmos {algos}; {} claves/IV embebidos probables; {} PEM; persistencia: {}.",
        count("crypto.key"),
        count("crypto.pem"),
        results.iter().find(|s| s.stage == Stage::Persistence).and_then(|s| s.tables.first()).map(|t| {
            let mut m: Vec<String> = t.rows.iter().filter_map(|r| r.first().map(|c| c.text.clone())).collect();
            m.sort();
            m.dedup();
            m.join(", ")
        }).filter(|s| !s.is_empty()).unwrap_or_else(|| "ninguna detectada".into())
    ));
    summary.push(format!(
        "Protecciones: {} — puntuación de dificultad {:.1}/10.",
        if score.reasons.is_empty() {
            "ninguna relevante".into()
        } else {
            score
                .reasons
                .iter()
                .map(|r| r.0.clone())
                .collect::<Vec<_>>()
                .join(", ")
        },
        score.value
    ));

    // Tablas consolidadas
    let mut sev = Table::new("Hallazgos por gravedad", &["Gravedad", "Nº"]);
    for s in [
        Severity::High,
        Severity::Medium,
        Severity::Low,
        Severity::Info,
    ] {
        sev.rows.push(vec![
            Cell::t(s.label()),
            Cell::t(all.iter().filter(|f| f.severity == s).count().to_string()),
        ]);
    }
    r.tables.push(sev);
    let mut prot = Table::new("Protecciones detectadas", &["Técnica", "Gravedad", "Dónde"]);
    for f in all.iter().filter(|f| {
        matches!(f.stage, Stage::ControlFlow | Stage::Obfuscation) && f.severity >= Severity::Medium
    }) {
        prot.rows.push(vec![
            Cell::t(&f.title),
            Cell::t(f.severity.label()),
            f.address
                .map(|a| Cell::a(format!("{a:#x}"), a))
                .unwrap_or_else(|| Cell::t("—")),
        ]);
    }
    if !prot.rows.is_empty() {
        r.tables.push(prot);
    }
    let mut inv = Table::new(
        "Inventario de secretos y endpoints",
        &["Tipo", "Valor", "Dónde"],
    );
    for f in all.iter().filter(|f| {
        matches!(
            f.id.as_str(),
            "crypto.key" | "crypto.pem" | "strings.secret" | "strings.xor"
        )
    }) {
        inv.rows.push(vec![
            Cell::t(f.id.split('.').nth(1).unwrap_or("")),
            Cell::t(&f.title),
            f.address
                .map(|a| Cell::a(format!("{a:#x}"), a))
                .unwrap_or_else(|| Cell::t("—")),
        ]);
    }
    if let Some(t) = net.and_then(|s| s.tables.iter().find(|t| t.title == "Mapa de endpoints")) {
        for row in t.rows.iter().take(50) {
            if let (Some(v), Some(k)) = (row.first(), row.get(1)) {
                inv.rows.push(vec![
                    Cell::t(format!("endpoint ({})", k.text)),
                    Cell::t(&v.text),
                    v.address
                        .map(|a| Cell::a(format!("{a:#x}"), a))
                        .unwrap_or_else(|| Cell::t("—")),
                ]);
            }
        }
    }
    if !inv.rows.is_empty() {
        r.tables.push(inv);
    }
    r.fact("Hallazgos totales", all.len());
    r.fact("Puntuación de dificultad", format!("{:.1}/10", score.value));
    (summary, score, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xor_reveal_finds_hidden_urls_only() {
        let hidden: Vec<u8> = b"https://secret.example.com"
            .iter()
            .map(|b| b ^ 0x5a)
            .collect();
        assert_eq!(
            xor_reveal(&hidden),
            Some((0x5a, "https://secret.example.com".to_string()))
        );
        assert_eq!(xor_reveal(b"application/json"), None);
        assert_eq!(xor_reveal(b"Too many attempts, locking out"), None);
        assert_eq!(xor_reveal(b"https://already.clear.com"), None);
    }
}
