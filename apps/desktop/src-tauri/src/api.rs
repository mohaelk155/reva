//! API de la app: funciones puras sobre una [`Session`], sin dependencia de
//! Tauri (testeables directamente). Las direcciones viajan como strings hex
//! (`"0x100004000"`) porque los números de JS pierden precisión por encima de 2^53.

use crate::session::Session;
use reva_analysis::listing::{function_lines, linear_lines, Line};
use reva_analysis::{StringCategory, StringKind, XrefKind};
use reva_core::Va;
use reva_macho::commands::Segment;
use serde::{Deserialize, Serialize};

pub type R<T> = Result<T, String>;

pub fn hx(v: Va) -> String {
    format!("{v:#x}")
}

pub fn parse_addr(s: &str) -> R<Va> {
    let t = s.trim();
    let h = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    u64::from_str_radix(h, 16).map_err(|_| format!("dirección inválida: {s}"))
}

fn kind_name(k: XrefKind) -> &'static str {
    match k {
        XrefKind::Call => "call",
        XrefKind::TailCall => "tailcall",
        XrefKind::Jump => "jump",
        XrefKind::CondJump => "cjump",
        XrefKind::JumpTable => "switch",
        XrefKind::ObjcMsgSend => "msgSend",
        XrefKind::Read => "read",
        XrefKind::Write => "write",
        XrefKind::AddrOf => "addr",
        XrefKind::DataPtr => "ptr",
    }
}

// ---------------------------------------------------------------------
// Meta / árbol
// ---------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub file: String,
    pub path: String,
    pub arch: String,
    pub archs: Vec<String>,
    pub file_type: String,
    pub uuid: Option<String>,
    pub platform: Option<String>,
    pub install_name: Option<String>,
    pub encrypted: bool,
    pub entry: Option<String>,
    pub functions: usize,
    pub strings: usize,
    pub classes: usize,
    pub methods: usize,
    pub stubs: usize,
    pub msgsends: usize,
    pub msgsends_resolved: usize,
    pub coverage: f64,
    pub holes: usize,
    pub load_ms: f64,
    pub fixups: String,
    pub timings: Vec<(String, f64)>,
    pub diagnostics: Vec<String>,
}

pub fn meta(s: &Session) -> Meta {
    let p = s.p();
    let img = &p.img;
    let a = &p.an;
    let fixups = match &img.chained {
        Some(c) => format!(
            "chained · {} rebases · {} binds",
            c.rebase_count(),
            c.bind_count()
        ),
        None if !img.binds.is_empty() => format!("dyld_info · {} binds", img.binds.len()),
        None => "ninguno".into(),
    };
    Meta {
        file: s.file_name.clone(),
        path: s.path.display().to_string(),
        arch: img.arch().to_string(),
        archs: s.archs.clone(),
        file_type: img.header.filetype.name(),
        uuid: img.uuid.clone(),
        platform: img
            .build
            .as_ref()
            .map(|b| format!("{} {} (SDK {})", b.platform, b.minos, b.sdk)),
        install_name: img.id_dylib.as_ref().map(|d| d.name.clone()),
        encrypted: img.is_encrypted(),
        entry: img.entry.map(hx),
        functions: a.functions.len(),
        strings: a
            .strings
            .iter()
            .filter(|x| {
                !a.is_cfstring_backing(x)
                    && !matches!(
                        x.kind,
                        StringKind::ObjcMethName
                            | StringKind::ObjcClassName
                            | StringKind::ObjcMethType
                    )
            })
            .count(),
        classes: p.objc.classes.len(),
        methods: p.objc.total_methods(),
        stubs: a.stubs.len(),
        msgsends: a.msgsends.len(),
        msgsends_resolved: a.msgsends.iter().filter(|m| m.imp.is_some()).count(),
        coverage: a.coverage.percent(),
        holes: a.coverage.holes.len(),
        load_ms: s.load_ms,
        fixups,
        timings: a
            .timings
            .iter()
            .map(|(n, t)| ((*n).to_string(), t * 1000.0))
            .collect(),
        diagnostics: img
            .diag
            .items
            .iter()
            .chain(p.objc.diag.items.iter())
            .chain(a.diag.items.iter())
            .map(|d| d.to_string())
            .collect(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionDto {
    pub name: String,
    pub addr: String,
    pub size: u64,
    pub kind: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentDto {
    pub name: String,
    pub vmaddr: String,
    pub vmsize: u64,
    pub prot: String,
    pub sections: Vec<SectionDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MethodDto {
    pub kind: String,
    pub name: String,
    pub imp: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassDto {
    pub name: String,
    pub address: String,
    pub superclass: Option<String>,
    pub external_super: bool,
    pub is_category: bool,
    pub protocols: Vec<String>,
    pub ivars: Vec<String>,
    pub methods: Vec<MethodDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    pub segments: Vec<SegmentDto>,
    pub classes: Vec<ClassDto>,
    pub imports: Vec<(String, String)>,
    pub string_categories: Vec<(String, usize)>,
}

pub fn tree(s: &Session) -> Tree {
    let p = s.p();
    let segments = p
        .img
        .segments
        .iter()
        .map(|seg| SegmentDto {
            name: seg.segname.clone(),
            vmaddr: hx(seg.vmaddr),
            vmsize: seg.vmsize,
            prot: Segment::prot_string(seg.initprot),
            sections: seg
                .sections
                .iter()
                .map(|x| SectionDto {
                    name: x.sectname.clone(),
                    addr: hx(x.addr),
                    size: x.size,
                    kind: x.kind_name().into(),
                })
                .collect(),
        })
        .collect();
    let mut classes: Vec<ClassDto> = p
        .objc
        .classes
        .iter()
        .map(|c| ClassDto {
            name: c.name.clone(),
            address: hx(c.address),
            superclass: c.superclass.clone(),
            external_super: c.superclass_external,
            is_category: false,
            protocols: c.protocols.clone(),
            ivars: c
                .ivars
                .iter()
                .map(|i| {
                    format!(
                        "{} {} @{}",
                        i.name,
                        i.type_encoding,
                        i.offset.map(|o| format!("{o:#x}")).unwrap_or_default()
                    )
                })
                .collect(),
            methods: c
                .all_methods()
                .map(|(k, m)| MethodDto {
                    kind: k.to_string(),
                    name: m.name.clone(),
                    imp: m.imp.map(hx),
                })
                .collect(),
        })
        .collect();
    classes.extend(p.objc.categories.iter().map(|c| {
        ClassDto {
            name: format!("{}({})", c.class_name, c.name),
            address: hx(c.address),
            superclass: None,
            external_super: c.class_external,
            is_category: true,
            protocols: c.protocols.clone(),
            ivars: vec![],
            methods: c
                .all_methods()
                .map(|(k, m)| MethodDto {
                    kind: k.to_string(),
                    name: m.name.clone(),
                    imp: m.imp.map(hx),
                })
                .collect(),
        }
    }));
    let mut cats: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for st in p.an.strings.iter().filter(|x| !p.an.is_cfstring_backing(x)) {
        *cats
            .entry(format!("{:?}", st.category).to_lowercase())
            .or_default() += 1;
    }
    Tree {
        segments,
        classes,
        imports: p
            .an
            .stubs
            .iter()
            .map(|st| (st.name.clone(), hx(st.address)))
            .collect(),
        string_categories: cats.into_iter().collect(),
    }
}

// ---------------------------------------------------------------------
// Funciones
// ---------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub total: usize,
    pub items: Vec<T>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FnRow {
    pub start: String,
    pub size: u64,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub demangled: Option<String>,
    pub source: String,
    pub callers: usize,
    pub flags: Vec<String>,
}

fn flags(f: &reva_analysis::Function, a: &reva_analysis::Analysis) -> Vec<String> {
    let mut v = Vec::new();
    if f.noreturn {
        v.push("noreturn".into());
    }
    if let Some(t) = f.thunk_to {
        v.push(format!("thunk→{}", a.describe(t)));
    }
    if !f.jump_tables.is_empty() {
        v.push(format!("switch×{}", f.jump_tables.len()));
    }
    if f.is_leaf() {
        v.push("leaf".into());
    }
    v
}

fn callers_count(a: &reva_analysis::Analysis, va: Va) -> usize {
    a.xrefs_to(va)
        .iter()
        .filter(|x| {
            matches!(
                x.kind,
                XrefKind::Call | XrefKind::TailCall | XrefKind::ObjcMsgSend
            )
        })
        .count()
}

pub fn list_functions(
    s: &Session,
    filter: Option<&str>,
    offset: usize,
    limit: usize,
) -> Page<FnRow> {
    let a = &s.p().an;
    let q = filter.map(str::to_lowercase).filter(|q| !q.is_empty());
    let matched: Vec<&reva_analysis::Function> = a
        .functions
        .iter()
        .filter(|f| {
            q.as_ref().is_none_or(|q| {
                f.name.to_lowercase().contains(q)
                    || a.demangled
                        .get(&f.start)
                        .is_some_and(|d| d.to_lowercase().contains(q))
            })
        })
        .collect();
    Page {
        total: matched.len(),
        items: matched
            .iter()
            .skip(offset)
            .take(limit)
            .map(|f| FnRow {
                start: hx(f.start),
                size: f.size(),
                name: f.name.clone(),
                demangled: a.demangled.get(&f.start).cloned(),
                source: format!("{:?}", f.source).to_lowercase(),
                callers: callers_count(a, f.start),
                flags: flags(f, a),
            })
            .collect(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineDto {
    pub addr: String,
    pub bytes: String,
    pub label: Option<String>,
    pub mnemonic: String,
    pub operands: String,
    pub comment: Option<String>,
    pub user_comment: Option<String>,
    pub target: Option<String>,
    /// El destino es el inicio de una función (navegable a otra función).
    pub target_is_function: bool,
}

pub(crate) fn line_dto(s: &Session, l: Line) -> LineDto {
    let a = &s.p().an;
    LineDto {
        addr: hx(l.addr),
        bytes: l.hex(),
        user_comment: s.comments.get(&l.addr).cloned(),
        target_is_function: l
            .target
            .is_some_and(|t| a.function(t).is_some() || a.stubs.iter().any(|x| x.address == t)),
        target: l.target.map(hx),
        label: l.label,
        mnemonic: l.mnemonic,
        operands: l.operands,
        comment: l.comment,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XrefDto {
    pub from: String,
    pub to: String,
    pub kind: String,
    /// Descripción del origen (`func+0x10`).
    pub desc: String,
}

fn xref_dto(a: &reva_analysis::Analysis, x: &reva_analysis::Xref, describe_from: bool) -> XrefDto {
    XrefDto {
        from: hx(x.from),
        to: hx(x.to),
        kind: kind_name(x.kind).into(),
        desc: if describe_from {
            a.describe(x.from)
        } else {
            a.describe(x.to)
        },
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalleeDto {
    pub address: String,
    pub name: String,
    pub external: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FnView {
    pub start: String,
    pub end: String,
    pub name: String,
    pub objc_method: Option<String>,
    pub size: u64,
    pub insns: usize,
    pub blocks: usize,
    pub source: String,
    pub flags: Vec<String>,
    pub callers: Vec<XrefDto>,
    pub callees: Vec<CalleeDto>,
    pub lines: Vec<LineDto>,
}

/// Desensamblado de la función que contiene `addr`.
pub fn function_view(s: &Session, addr: &str) -> R<FnView> {
    let va = parse_addr(addr)?;
    let p = s.p();
    let a = &p.an;
    let f = a
        .function_containing(va)
        .ok_or_else(|| format!("{va:#x} no pertenece a ninguna función"))?;
    let lines = function_lines(&p.img, a, f)
        .into_iter()
        .map(|l| line_dto(s, l))
        .collect();
    let stub_names: std::collections::HashMap<Va, &str> = a
        .stubs
        .iter()
        .map(|x| (x.address, x.name.as_str()))
        .collect();
    Ok(FnView {
        start: hx(f.start),
        end: hx(f.end),
        name: f.name.clone(),
        objc_method: f
            .objc_method
            .clone()
            .filter(|m| m != &f.name)
            .or_else(|| a.demangled.get(&f.start).cloned()),
        size: f.size(),
        insns: f.insn_count,
        blocks: f.blocks.len(),
        source: format!("{:?}", f.source).to_lowercase(),
        flags: flags(f, a),
        callers: a
            .xrefs_to(f.start)
            .iter()
            .filter(|x| {
                matches!(
                    x.kind,
                    XrefKind::Call | XrefKind::TailCall | XrefKind::ObjcMsgSend | XrefKind::DataPtr
                )
            })
            .map(|x| xref_dto(a, x, true))
            .collect(),
        callees: f
            .callees
            .iter()
            .map(|&c| CalleeDto {
                address: hx(c),
                name: a
                    .pretty
                    .get(&c)
                    .cloned()
                    .or_else(|| stub_names.get(&c).map(|n| (*n).to_string()))
                    .unwrap_or_else(|| a.describe(c)),
                external: stub_names.contains_key(&c),
            })
            .collect(),
        lines,
    })
}

/// `count` instrucciones lineales desde `addr`.
pub fn linear_view(s: &Session, addr: &str, count: usize) -> R<Vec<LineDto>> {
    let va = parse_addr(addr)?;
    let p = s.p();
    Ok(linear_lines(&p.img, &p.an, va, count.min(20_000))
        .into_iter()
        .map(|l| line_dto(s, l))
        .collect())
}

// ---------------------------------------------------------------------
// Strings, xrefs, inspector, búsqueda
// ---------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrRow {
    pub address: String,
    pub value: String,
    pub category: String,
    pub kind: String,
    pub section: String,
    pub xrefs: usize,
    pub first_use: Option<String>,
    pub first_use_addr: Option<String>,
}

pub fn list_strings(
    s: &Session,
    filter: Option<&str>,
    category: Option<&str>,
    offset: usize,
    limit: usize,
) -> R<Page<StrRow>> {
    let a = &s.p().an;
    let cat = match category.filter(|c| !c.is_empty() && *c != "all") {
        Some(c) => {
            Some(StringCategory::parse(c).ok_or_else(|| format!("categoría desconocida: {c}"))?)
        }
        None => None,
    };
    let q = filter.map(str::to_lowercase).filter(|q| !q.is_empty());
    let matched: Vec<&reva_analysis::StringItem> = a
        .strings
        .iter()
        .filter(|x| !a.is_cfstring_backing(x))
        .filter(|x| {
            cat.is_some()
                || !matches!(
                    x.kind,
                    StringKind::ObjcMethName | StringKind::ObjcClassName | StringKind::ObjcMethType
                )
        })
        .filter(|x| cat.is_none_or(|c| x.category == c))
        .filter(|x| {
            q.as_ref()
                .is_none_or(|q| x.value.to_lowercase().contains(q))
        })
        .collect();
    Ok(Page {
        total: matched.len(),
        items: matched
            .iter()
            .skip(offset)
            .take(limit)
            .map(|x| {
                let refs = a.string_xrefs(x);
                StrRow {
                    address: hx(x.address),
                    value: x.value.clone(),
                    category: format!("{:?}", x.category).to_lowercase(),
                    kind: format!("{:?}", x.kind).to_lowercase(),
                    section: x.section.clone(),
                    xrefs: refs.len(),
                    first_use: refs.first().map(|r| a.describe(r.from)),
                    first_use_addr: refs.first().map(|r| hx(r.from)),
                }
            })
            .collect(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Xrefs {
    pub address: String,
    pub name: String,
    pub to: Vec<XrefDto>,
    pub from: Vec<XrefDto>,
}

pub fn xrefs(s: &Session, addr: &str) -> R<Xrefs> {
    let va = parse_addr(addr)?;
    let a = &s.p().an;
    let to: Vec<XrefDto> = match a.string_at(va) {
        Some(st) => a
            .string_xrefs(st)
            .iter()
            .map(|x| xref_dto(a, x, true))
            .collect(),
        None => a
            .xrefs_to(va)
            .iter()
            .map(|x| xref_dto(a, x, true))
            .collect(),
    };
    let from_raw = match a.function(va) {
        Some(f) => a.xrefs_from_range(f.start, f.end).to_vec(),
        None => a.xrefs_from(va).to_vec(),
    };
    let from = from_raw
        .iter()
        .filter(|x| !matches!(x.kind, XrefKind::CondJump | XrefKind::Jump))
        .map(|x| xref_dto(a, x, false))
        .collect();
    Ok(Xrefs {
        address: hx(va),
        name: a.describe(va),
        to,
        from,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspect {
    pub address: String,
    pub name: Option<String>,
    pub kind: String,
    pub segment: Option<String>,
    pub section: Option<String>,
    pub function: Option<String>,
    pub function_start: Option<String>,
    pub offset: Option<u64>,
    pub string: Option<String>,
    pub string_category: Option<String>,
    pub msgsend: Option<String>,
    pub ivar: Option<String>,
    pub bytes: Option<String>,
    pub comment: Option<String>,
    pub xrefs_to: Vec<XrefDto>,
    pub xrefs_to_total: usize,
    pub xrefs_from: Vec<XrefDto>,
}

pub fn inspect(s: &Session, addr: &str) -> R<Inspect> {
    let va = parse_addr(addr)?;
    let p = s.p();
    let a = &p.an;
    let img = &p.img;
    let func = a.function_containing(va);
    let st = a.string_at(va);
    let kind = if a.function(va).is_some() {
        "function"
    } else if func.is_some() {
        "code"
    } else if st.is_some() {
        "string"
    } else if a.stubs.iter().any(|x| x.address == va) {
        "import"
    } else if img.section_containing(va).is_some() {
        "data"
    } else {
        "unknown"
    };
    let to_all: Vec<reva_analysis::Xref> = match st {
        Some(st) => a.string_xrefs(st),
        None => a.xrefs_to(va).to_vec(),
    };
    Ok(Inspect {
        address: hx(va),
        name: a.name(va).map(str::to_string),
        kind: kind.into(),
        segment: img.segment_containing(va).map(|x| x.segname.clone()),
        section: img.section_containing(va).map(|x| x.full_name()),
        function: func.map(|f| f.name.clone()),
        function_start: func.map(|f| hx(f.start)),
        offset: func.map(|f| va - f.start),
        string: st.map(|x| x.value.clone()),
        string_category: st.map(|x| format!("{:?}", x.category).to_lowercase()),
        msgsend: a.msgsend_at(va).map(|m| {
            let imp = m.imp.map(|i| format!(" → {i:#x}")).unwrap_or_default();
            format!("{}{imp}", m.label)
        }),
        ivar: a.ivar_accesses.get(&va).cloned(),
        bytes: img.read_bytes(va, 16).map(|b| {
            b.iter()
                .map(|x| format!("{x:02x}"))
                .collect::<Vec<_>>()
                .join(" ")
        }),
        comment: s.comments.get(&va).cloned(),
        xrefs_to_total: to_all.len(),
        xrefs_to: to_all
            .iter()
            .take(200)
            .map(|x| xref_dto(a, x, true))
            .collect(),
        xrefs_from: a
            .xrefs_from(va)
            .iter()
            .take(50)
            .map(|x| xref_dto(a, x, false))
            .collect(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub kind: String,
    pub address: String,
    pub label: String,
    pub detail: String,
}

/// Búsqueda global (funciones, métodos, strings, imports, clases, símbolos, direcciones).
pub fn search(s: &Session, query: &str, limit: usize) -> Vec<Hit> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let mut out = Vec::new();
    if let Ok(va) = parse_addr(&q) {
        if q.starts_with("0x") || q.len() >= 6 {
            let a = &s.p().an;
            out.push(Hit {
                kind: "address".into(),
                address: hx(va),
                label: format!("Ir a {va:#x}"),
                detail: a.describe(va),
            });
        }
    }
    // Orden: tipo de resultado (función/método < clase < import < símbolo < string)
    // y, dentro de cada tipo, coincidencia (prefijo < inicio de palabra < contenido).
    let kind_rank = |k: &str| match k {
        "function" | "method" => 0u32,
        "class" => 1,
        "import" => 2,
        "symbol" => 3,
        _ => 4,
    };
    let mut scored: Vec<(u32, usize, &crate::session::SearchEntry)> = Vec::new();
    for e in &s.search {
        let Some(pos) = e.key.find(&q) else { continue };
        let word_start = pos == 0
            || e.key.as_bytes().get(pos - 1).is_some_and(|b| {
                matches!(b, b' ' | b'[' | b'(' | b'_' | b'.' | b'/' | b':' | b'$')
            });
        let m = if pos == 0 || (pos == 2 && (e.key.starts_with("-[") || e.key.starts_with("+["))) {
            0
        } else if word_start {
            1
        } else {
            2
        };
        scored.push((kind_rank(e.kind) * 10 + m, e.key.len(), e));
    }
    scored.sort_by_key(|&(score, len, e)| (score, len, e.address));
    for (_, _, e) in scored.into_iter().take(limit.saturating_sub(out.len())) {
        out.push(Hit {
            kind: e.kind.into(),
            address: hx(e.address),
            label: e.label.clone(),
            detail: e.detail.clone(),
        });
    }
    out
}

/// Resuelve `0x…`, un nombre o `-[Clase sel]`.
pub fn resolve(s: &Session, query: &str) -> R<String> {
    s.p()
        .an
        .resolve(query)
        .map(hx)
        .ok_or_else(|| format!("no encuentro '{query}'"))
}

// ---------------------------------------------------------------------
// Exportación
// ---------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    /// prefix | class | contains | all | function
    pub kind: String,
    #[serde(default)]
    pub value: String,
    pub depth: u32,
    /// md | txt | json | html
    pub format: String,
    pub path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub path: String,
    pub functions: usize,
    pub bytes: u64,
}

pub fn export(s: &Session, req: &ExportRequest) -> R<ExportResult> {
    use reva_export::{Format, Options, Selection};
    let selection = match req.kind.as_str() {
        "prefix" => Selection::Prefix(req.value.clone()),
        "class" => Selection::Class(req.value.clone()),
        "contains" => Selection::Contains(req.value.clone()),
        "function" => Selection::Names(vec![req.value.clone()]),
        "all" => Selection::All,
        k => return Err(format!("selección desconocida: {k}")),
    };
    let format =
        Format::parse(&req.format).ok_or_else(|| format!("formato desconocido: {}", req.format))?;
    let p = s.p();
    let doc = reva_export::build(
        &p.img,
        &p.objc,
        &p.an,
        &s.file_name,
        &Options {
            selection,
            depth: req.depth,
            ..Default::default()
        },
    );
    if doc.roots.is_empty() {
        return Err("ninguna función coincide".into());
    }
    let f = std::fs::File::create(&req.path).map_err(|e| format!("{}: {e}", req.path))?;
    let mut w = std::io::BufWriter::new(f);
    reva_export::render(&doc, format, &mut w).map_err(|e| e.to_string())?;
    std::io::Write::flush(&mut w).map_err(|e| e.to_string())?;
    Ok(ExportResult {
        path: req.path.clone(),
        functions: doc.functions.len(),
        bytes: std::fs::metadata(&req.path).map(|m| m.len()).unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use std::path::PathBuf;

    fn app() -> Session {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/App_arm64");
        Session::open(&p, None).unwrap()
    }

    #[test]
    fn open_meta_tree() {
        let s = app();
        let m = meta(&s);
        assert_eq!(m.functions, 15);
        assert_eq!(m.arch, "arm64");
        let t = tree(&s);
        let gate = t
            .classes
            .iter()
            .find(|c| c.name == "AuthGateViewController")
            .unwrap();
        assert!(
            gate.methods
                .iter()
                .any(|x| x.name == "beginInitialValidation"
                    && x.imp.as_deref() == Some("0x1000041fc"))
        );
    }

    #[test]
    fn function_and_navigation() {
        let s = app();
        let v = function_view(&s, "0x1000041fc").unwrap();
        assert_eq!(v.name, "-[AuthGateViewController beginInitialValidation]");
        assert_eq!(v.callers.len(), 2);
        assert!(v.lines.iter().any(|l| l
            .comment
            .as_deref()
            .is_some_and(|c| c.contains("-[NetworkClient sendRequest:]"))));
        // Desde una instrucción interior también se encuentra la función.
        assert_eq!(
            function_view(&s, "0x100004230").unwrap().start,
            "0x1000041fc"
        );
        assert_eq!(
            resolve(&s, "-[NetworkClient fetchConfig]").unwrap(),
            "0x100004184"
        );
    }

    #[test]
    fn search_strings_xrefs_inspect() {
        let s = app();
        let hits = search(&s, "fetch", 50);
        assert_eq!(
            hits[0].label, "-[NetworkClient fetchConfig]",
            "los métodos van antes que las strings"
        );
        let hits = search(&s, "validate", 50);
        assert!(hits
            .iter()
            .any(|h| h.kind == "method" && h.label == "-[AuthGateViewController validate:]"));
        assert!(hits
            .iter()
            .any(|h| h.kind == "string" && h.label.contains("api.example.com")));
        assert_eq!(search(&s, "0x100004184", 5)[0].kind, "address");
        let urls = list_strings(&s, None, Some("url"), 0, 50).unwrap();
        assert_eq!(urls.total, 1);
        let x = xrefs(&s, &urls.items[0].address).unwrap();
        assert_eq!(x.to.len(), 1);
        let i = inspect(&s, "0x10000421c").unwrap();
        assert_eq!(i.kind, "code");
        assert!(i.msgsend.unwrap().contains("+[NetworkClient shared]"));
    }

    #[test]
    fn rename_updates_everything() {
        let mut s = app();
        s.rename(0x1000040d4, "computeChecksum");
        assert!(search(&s, "computechecksum", 5)
            .iter()
            .any(|h| h.address == "0x1000040d4"));
        let v = function_view(&s, "0x100004280").unwrap();
        assert!(
            v.lines
                .iter()
                .any(|l| l.operands.contains("computeChecksum")),
            "las llamadas usan el nombre nuevo"
        );
    }

    #[test]
    fn export_to_file() {
        let s = app();
        let path = std::env::temp_dir().join("reva_api_export.md");
        let r = export(
            &s,
            &ExportRequest {
                kind: "class".into(),
                value: "AuthGateViewController".into(),
                depth: 1,
                format: "md".into(),
                path: path.display().to_string(),
            },
        )
        .unwrap();
        assert_eq!(r.functions, 9);
        assert!(r.bytes > 1000);
    }
}

// ---------------------------------------------------------------- Swift

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwiftMethodDto {
    pub imp: String,
    pub kind: String,
    pub name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwiftTypeDto {
    pub address: String,
    pub kind: String,
    pub full_name: String,
    pub declaration: String,
    pub access_function: Option<String>,
    pub fields: usize,
    pub methods: Vec<SwiftMethodDto>,
    pub conformances: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwiftDto {
    pub types: Vec<SwiftTypeDto>,
    pub protocols: Vec<(String, String)>,
    pub conformances: Vec<(String, String, Option<String>)>,
}

pub fn swift(s: &Session) -> SwiftDto {
    let a = &s.p().an;
    let name_of = |va: Va| a.demangled.get(&va).or_else(|| a.names.get(&va)).cloned();
    SwiftDto {
        types: a
            .swift
            .types
            .iter()
            .map(|t| SwiftTypeDto {
                address: hx(t.address),
                kind: t.kind.keyword().into(),
                full_name: t.full_name.clone(),
                declaration: t.declaration_with(name_of),
                access_function: t.access_function.map(hx),
                fields: t.fields.len(),
                methods: t
                    .methods
                    .iter()
                    .map(|m| SwiftMethodDto {
                        imp: hx(m.imp),
                        kind: m.kind.into(),
                        name: name_of(m.imp).unwrap_or_else(|| hx(m.imp)),
                    })
                    .collect(),
                conformances: t.conformances.clone(),
            })
            .collect(),
        protocols: a
            .swift
            .protocols
            .iter()
            .map(|p| (hx(p.address), p.full_name.clone()))
            .collect(),
        conformances: a
            .swift
            .conformances
            .iter()
            .map(|(t, p, w)| (t.clone(), p.clone(), w.map(hx)))
            .collect(),
    }
}

// ---------------------------------------------------------------- decompilador

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PseudoLine {
    pub text: String,
    pub addr: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PseudoDto {
    pub function: String,
    pub name: String,
    pub signature: String,
    pub lines: Vec<PseudoLine>,
    pub warnings: Vec<String>,
    pub ms: f64,
}

pub fn decompile(s: &Session, addr: Va) -> Result<PseudoDto, String> {
    let t0 = std::time::Instant::now();
    let p = s.p();
    let d = reva_decomp::decompile(&p.img, &p.an, addr)?;
    Ok(PseudoDto {
        function: hx(d.function),
        name: d.name,
        signature: d.signature,
        lines: d
            .lines
            .into_iter()
            .map(|l| PseudoLine {
                text: l.text,
                addr: l.addr.map(hx),
            })
            .collect(),
        warnings: d.warnings,
        ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}
