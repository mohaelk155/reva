//! Construcción del [`ExportDoc`] a partir del análisis.

use crate::model::*;
use reva_analysis::listing::{describe_data, function_lines};
use reva_analysis::{Analysis, Function, StringKind, XrefKind};
use reva_core::Va;
use reva_macho::objc::ObjcMetadata;
use reva_macho::{MachO, Ptr};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

fn class_matches(f: &Function, class: &str) -> bool {
    let n = f.objc_method.as_deref().unwrap_or(&f.name);
    for k in ["-[", "+["] {
        if let Some(rest) = n.strip_prefix(k) {
            if rest
                .strip_prefix(class)
                .is_some_and(|r| r.starts_with(' ') || r.starts_with('('))
            {
                return true;
            }
        }
    }
    false
}

fn names_match(f: &Function, pred: impl Fn(&str) -> bool) -> bool {
    pred(&f.name) || f.objc_method.as_deref().is_some_and(&pred)
}

/// Funciones raíz según la selección.
pub fn select_roots(a: &Analysis, sel: &Selection) -> Vec<Va> {
    let mut v: Vec<Va> = match sel {
        Selection::All => a.functions.iter().map(|f| f.start).collect(),
        Selection::Prefix(p) => a
            .functions
            .iter()
            .filter(|f| names_match(f, |n| n.starts_with(p.as_str())))
            .map(|f| f.start)
            .collect(),
        Selection::Contains(p) => a
            .functions
            .iter()
            .filter(|f| names_match(f, |n| n.contains(p.as_str())))
            .map(|f| f.start)
            .collect(),
        Selection::Class(c) => a
            .functions
            .iter()
            .filter(|f| class_matches(f, c))
            .map(|f| f.start)
            .collect(),
        Selection::Range { start, end } => a
            .functions
            .iter()
            .filter(|f| f.start >= *start && f.start < *end)
            .map(|f| f.start)
            .collect(),
        Selection::Names(ns) => ns
            .iter()
            .filter_map(|n| a.resolve(n))
            .filter_map(|va| a.function_containing(va).map(|f| f.start))
            .collect(),
    };
    v.sort_unstable();
    v.dedup();
    v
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

/// Valor legible de un dato no-string.
fn data_value(img: &MachO, a: &Analysis, t: Va) -> String {
    if let Some(n) = a.name(t) {
        if let Some(sel) = n.strip_prefix("selRef_") {
            return format!("sel \"{sel}\"");
        }
        if let Some(c) = n
            .strip_prefix("classRef_")
            .or_else(|| n.strip_prefix("superRef_"))
        {
            return format!("class {c}");
        }
    }
    let d = describe_data(img, a, t);
    if d.starts_with("selRef_")
        || d.starts_with("classRef_")
        || d.starts_with("superRef_")
        || d.starts_with('&')
    {
        return d;
    }
    // Contenido: puntero resuelto u 8–16 bytes en hex.
    let ptr = match img.ptr(t) {
        Ptr::Addr { va, .. } => Some(format!("→ {}", a.describe(va))),
        Ptr::Import { name, .. } => Some(format!("→ {name}")),
        _ => None,
    };
    if let Some(p) = ptr.filter(|_| {
        img.section_containing(t)
            .is_some_and(|s| !s.has_code() && s.sectname != "__cstring")
    }) {
        return p;
    }
    if img.section_containing(t).is_some_and(|s| s.is_zerofill()) {
        return "(zerofill: 0 al cargar)".into();
    }
    match img.read_bytes(t, 16) {
        Some(b) => b
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect::<Vec<_>>()
            .join(" "),
        None => "(sin datos en fichero: zerofill/bss)".into(),
    }
}

/// Construye el documento de exportación.
pub fn build(
    img: &MachO,
    _objc: &ObjcMetadata,
    a: &Analysis,
    file: &str,
    opts: &Options,
) -> ExportDoc {
    let roots = select_roots(a, &opts.selection);
    let stub_names: HashMap<Va, &str> = a
        .stubs
        .iter()
        .map(|s| (s.address, s.name.as_str()))
        .collect();

    // ---------- BFS de dependencias ----------
    let mut order: BTreeMap<Va, (u32, Option<Va>)> = BTreeMap::new();
    let mut queue: VecDeque<Va> = VecDeque::new();
    for &r in &roots {
        order.insert(r, (0, None));
        queue.push_back(r);
    }
    let mut truncated = false;
    while let Some(f) = queue.pop_front() {
        let Some((d, _)) = order.get(&f).copied() else {
            continue;
        };
        let Some(func) = a.function(f) else { continue };
        let mut next: Vec<(Va, u32)> = Vec::new();
        for &c in &func.callees {
            if stub_names.contains_key(&c) || a.function(c).is_none() {
                continue;
            }
            next.push((c, d + 1));
        }
        // Los thunks no consumen profundidad: se sigue a su destino.
        if let Some(t) = func.thunk_to {
            if a.function(t).is_some() {
                next.push((t, d));
            }
        }
        for (c, nd) in next {
            if nd > opts.depth || order.contains_key(&c) {
                continue;
            }
            if order.len() >= opts.max_functions {
                truncated = true;
                break;
            }
            order.insert(c, (nd, Some(f)));
            queue.push_back(c);
        }
    }
    let included: HashSet<Va> = order.keys().copied().collect();

    // Orden: raíces por dirección, luego dependencias por (nivel, dirección).
    let mut seq: Vec<(Va, u32, Option<Va>)> =
        order.iter().map(|(&va, &(d, via))| (va, d, via)).collect();
    seq.sort_by_key(|&(va, d, _)| (d, va));

    let mut functions = Vec::with_capacity(seq.len());
    let mut all_strings: BTreeMap<Va, StrUse> = BTreeMap::new();
    let mut imports: BTreeMap<Va, ImportUse> = BTreeMap::new();
    let mut selectors: BTreeSet<String> = BTreeSet::new();
    let mut classes: BTreeSet<String> = BTreeSet::new();
    let mut edges: BTreeSet<(Va, Va)> = BTreeSet::new();

    for (va, depth, via) in seq {
        let Some(f) = a.function(va) else { continue };

        // Llamantes.
        let mut callers: Vec<FuncRef> = a
            .xrefs_to(f.start)
            .iter()
            .filter(|x| {
                matches!(
                    x.kind,
                    XrefKind::Call | XrefKind::TailCall | XrefKind::ObjcMsgSend | XrefKind::DataPtr
                )
            })
            .map(|x| {
                let owner = a.function_containing(x.from);
                FuncRef {
                    address: owner.map(|o| o.start).unwrap_or(x.from),
                    name: a.describe(x.from),
                    site: x.from,
                    kind: kind_name(x.kind).into(),
                    included: owner.is_some_and(|o| included.contains(&o.start)),
                    external: false,
                }
            })
            .collect();
        callers.sort_by_key(|c| (c.address, c.site));

        // Llamados (funciones locales e imports).
        let mut callees: Vec<FuncRef> = Vec::new();
        for &c in &f.callees {
            if let Some(n) = stub_names.get(&c) {
                callees.push(FuncRef {
                    address: c,
                    name: (*n).into(),
                    site: c,
                    kind: "import".into(),
                    included: false,
                    external: true,
                });
                let iu = imports.entry(c).or_insert_with(|| ImportUse {
                    name: (*n).into(),
                    stub: c,
                    users: vec![],
                });
                if !iu.users.contains(&f.start) {
                    iu.users.push(f.start);
                }
            } else if let Some(cf) = a.function(c) {
                let inc = included.contains(&c);
                callees.push(FuncRef {
                    address: c,
                    name: cf.name.clone(),
                    site: c,
                    kind: "call".into(),
                    included: inc,
                    external: false,
                });
                if inc {
                    edges.insert((f.start, c));
                }
            }
        }

        // Referencias a datos desde el cuerpo.
        let mut strs: BTreeMap<Va, StrUse> = BTreeMap::new();
        let mut data: BTreeMap<Va, DataUse> = BTreeMap::new();
        for b in &f.blocks {
            for x in a.xrefs_from_range(b.start, b.end) {
                if !matches!(x.kind, XrefKind::Read | XrefKind::Write | XrefKind::AddrOf) {
                    continue;
                }
                if a.function(x.to).is_some()
                    || img.section_containing(x.to).is_some_and(|s| s.has_code())
                {
                    continue; // referencias a código (adr a loc_/jump tables)
                }
                if let Some(s) = a.string_at(x.to) {
                    if s.kind == StringKind::ObjcMethName {
                        selectors.insert(s.value.clone());
                    }
                    let e = strs.entry(s.address).or_insert_with(|| StrUse {
                        address: s.address,
                        value: s.value.clone(),
                        category: format!("{:?}", s.category).to_lowercase(),
                        kind: format!("{:?}", s.kind).to_lowercase(),
                        sites: vec![],
                    });
                    e.sites.push(x.from);
                    continue;
                }
                let name = a
                    .name(x.to)
                    .map(str::to_string)
                    .unwrap_or_else(|| a.describe(x.to));
                if let Some(sel) = name.strip_prefix("selRef_") {
                    selectors.insert(sel.to_string());
                }
                if let Some(c) = name
                    .strip_prefix("classRef_")
                    .or_else(|| name.strip_prefix("superRef_"))
                {
                    classes.insert(c.to_string());
                }
                let e = data.entry(x.to).or_insert_with(|| DataUse {
                    address: x.to,
                    section: img
                        .section_containing(x.to)
                        .map(|s| s.full_name())
                        .unwrap_or_default(),
                    value: data_value(img, a, x.to),
                    name,
                    access: kind_name(x.kind).into(),
                    sites: vec![],
                });
                if !e.access.contains(kind_name(x.kind)) {
                    e.access = format!("{}/{}", e.access, kind_name(x.kind));
                }
                e.sites.push(x.from);
            }
        }
        for s in strs.values() {
            let g = all_strings.entry(s.address).or_insert_with(|| StrUse {
                sites: vec![],
                ..s.clone()
            });
            g.sites.extend(&s.sites);
        }

        // objc_msgSend dentro de la función.
        let msgsends: Vec<MsgUse> = a
            .msgsends
            .iter()
            .filter(|m| f.contains(m.call))
            .map(|m| {
                // `alloc+init` (objc_alloc_init) son dos selectores reales.
                for sel in m.selector.split('+') {
                    selectors.insert(sel.to_string());
                }
                match &m.receiver {
                    reva_analysis::Receiver::Class(c) | reva_analysis::Receiver::Instance(c) => {
                        classes.insert(c.clone());
                    }
                    _ => {}
                }
                MsgUse {
                    site: m.call,
                    label: m.label.clone(),
                    imp: m.imp,
                    unique: m.by_unique_impl,
                }
            })
            .collect();
        for m in &msgsends {
            if let Some(imp) = m.imp {
                if included.contains(&imp) {
                    edges.insert((f.start, imp));
                }
            }
        }
        let mut ivars: Vec<(Va, String)> = a
            .ivar_accesses
            .iter()
            .filter(|(pc, _)| f.contains(**pc))
            .map(|(pc, s)| (*pc, s.clone()))
            .collect();
        ivars.sort();

        let mut flags = Vec::new();
        if f.noreturn {
            flags.push("noreturn".to_string());
        }
        if let Some(t) = f.thunk_to {
            flags.push(format!("thunk→{}", a.describe(t)));
        }
        if !f.jump_tables.is_empty() {
            flags.push(format!("switch×{}", f.jump_tables.len()));
        }
        if f.is_leaf() {
            flags.push("leaf".into());
        }

        functions.push(ExportFunction {
            address: f.start,
            end: f.end,
            name: f.name.clone(),
            objc_method: f.objc_method.clone().filter(|m| m != &f.name),
            depth,
            via,
            size: f.size(),
            insn_count: f.insn_count,
            blocks: f.blocks.len(),
            source: format!("{:?}", f.source).to_lowercase(),
            flags,
            callers,
            callees,
            strings: strs.into_values().collect(),
            data: data.into_values().collect(),
            msgsends,
            ivars,
            lines: if opts.disassembly {
                function_lines(img, a, f)
            } else {
                vec![]
            },
        });
    }
    for s in all_strings.values_mut() {
        s.sites.sort_unstable();
        s.sites.dedup();
    }
    for i in imports.values_mut() {
        i.users.sort_unstable();
    }

    ExportDoc {
        tool: format!("Reva {}", env!("CARGO_PKG_VERSION")),
        binary: BinaryInfo {
            file: file.to_string(),
            arch: img.arch().to_string(),
            filetype: img.header.filetype.name(),
            uuid: img.uuid.clone(),
            platform: img
                .build
                .as_ref()
                .map(|b| format!("{} {}", b.platform, b.minos)),
            install_name: img.id_dylib.as_ref().map(|d| d.name.clone()),
            functions_total: a.functions.len(),
            coverage_percent: a.coverage.percent(),
        },
        selection: opts.selection.clone(),
        depth: opts.depth,
        roots,
        truncated,
        functions,
        strings: all_strings.into_values().collect(),
        imports: imports.into_values().collect(),
        selectors: selectors.into_iter().collect(),
        classes: classes.into_iter().collect(),
        edges: edges.into_iter().collect(),
    }
}
