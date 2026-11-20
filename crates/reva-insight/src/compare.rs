//! Comparación: funciones (por dimensiones, con "unknown" explícito),
//! emparejado entre binarios, artefactos genéricos y cambios de comportamiento.

use crate::graph::{callees, node_name, resolve_function, unresolved_indirect};
use crate::Outcome;
use reva_analysis::listing::function_lines;
use reva_core::evidence::{Coverage, Limitation, Location, RelationshipCoverage, Status};
use reva_core::Va;
use reva_engine::Session;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub fn side<'s>(s: &'s Session) -> reva_diff::Side<'s, 's> {
    let p = s.p();
    reva_diff::Side {
        img: &p.img,
        objc: &p.objc,
        an: &p.an,
        file: s.file_name.clone(),
    }
}

struct Profile {
    insns: usize,
    blocks: usize,
    edges: usize,
    callees: BTreeSet<String>,
    unnamed_callees: usize,
    strings: BTreeSet<String>,
    imports: BTreeSet<String>,
    hist: BTreeMap<String, u32>,
    indirect: usize,
    size: u64,
}

fn profile(s: &Session, va: Va) -> Option<Profile> {
    let p = s.p();
    let a = &p.an;
    let f = a.function(va)?;
    let mut callee_names = BTreeSet::new();
    let mut unnamed = 0;
    let mut imports = BTreeSet::new();
    for (t, _, _) in callees(s, f) {
        let n = node_name(s, t);
        if n.starts_with("sub_") {
            unnamed += 1;
        } else if a.stubs.iter().any(|x| x.address == t) {
            imports.insert(n.clone());
            callee_names.insert(n);
        } else {
            callee_names.insert(n);
        }
    }
    let strings: BTreeSet<String> = a
        .xrefs_from_range(f.start, f.end)
        .iter()
        .filter_map(|x| a.string_at(x.to).map(|st| st.value.clone()))
        .collect();
    let mut hist = BTreeMap::new();
    for l in function_lines(&p.img, a, f) {
        *hist.entry(l.mnemonic.clone()).or_insert(0u32) += 1;
    }
    Some(Profile {
        insns: f.insn_count,
        blocks: f.blocks.len(),
        edges: f.blocks.iter().map(|b| b.succs.len()).sum(),
        callees: callee_names,
        unnamed_callees: unnamed,
        strings,
        imports,
        hist,
        indirect: unresolved_indirect(s, f).len(),
        size: f.size(),
    })
}

fn set_dim(a: &BTreeSet<String>, b: &BTreeSet<String>) -> Value {
    let added: Vec<&String> = b.difference(a).collect();
    let removed: Vec<&String> = a.difference(b).collect();
    json!({ "status": if added.is_empty() && removed.is_empty() { "equal" } else { "different" }, "added": added, "removed": removed, "common": a.intersection(b).count() })
}

fn hist_sim(a: &BTreeMap<String, u32>, b: &BTreeMap<String, u32>) -> f64 {
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let (mut inter, mut uni) = (0u32, 0u32);
    for k in keys {
        let x = a.get(k).copied().unwrap_or(0);
        let y = b.get(k).copied().unwrap_or(0);
        inter += x.min(y);
        uni += x.max(y);
    }
    if uni == 0 {
        1.0
    } else {
        f64::from(inter) / f64::from(uni)
    }
}

/// Compara dos funciones (pueden ser de binarios distintos).
pub fn compare_functions(
    sa: &Session,
    fa: &str,
    sb: &Session,
    fb: &str,
) -> Result<Outcome, String> {
    let va = resolve_function(sa, fa)?;
    let vb = resolve_function(sb, fb)?;
    let (Some(a), Some(b)) = (profile(sa, va), profile(sb, vb)) else {
        return Err(
            "alguna de las dos no es una función local (los imports no tienen cuerpo)".into(),
        );
    };
    let mut dims = Map::new();
    let num = |x: usize, y: usize| json!({ "status": if x == y { "equal" } else { "different" }, "a": x, "b": y });
    dims.insert("instructions".into(), num(a.insns, b.insns));
    dims.insert("basic_blocks".into(), num(a.blocks, b.blocks));
    let cc = |p: &Profile| p.edges as i64 - p.blocks as i64 + 2;
    dims.insert("cyclomatic_complexity".into(), json!({ "status": if cc(&a) == cc(&b) { "equal" } else { "different" }, "a": cc(&a), "b": cc(&b) }));
    dims.insert("size_bytes".into(), json!({ "status": if a.size == b.size { "equal" } else { "different" }, "a": a.size, "b": b.size }));
    // llamadas: si hay indirectas o llamadas sin nombre, la comparación de destinos es "unknown"
    let mut calls = set_dim(&a.callees, &b.callees);
    if a.indirect > 0 || b.indirect > 0 {
        calls["status"] = json!("unknown");
        calls["reason"] = json!(format!(
            "llamadas indirectas sin resolver (a: {}, b: {})",
            a.indirect, b.indirect
        ));
    } else if a.unnamed_callees > 0 || b.unnamed_callees > 0 {
        calls["unnamed_callees"] = json!({ "a": a.unnamed_callees, "b": b.unnamed_callees });
        if calls["status"] == "equal" && a.unnamed_callees != b.unnamed_callees {
            calls["status"] = json!("different");
        } else if calls["status"] == "equal" {
            calls["status"] = json!("unknown");
            calls["reason"] = json!("hay llamadas a funciones sin nombre: su identidad entre binarios no se puede afirmar");
        }
    }
    dims.insert("callees".into(), calls);
    dims.insert("imports_called".into(), set_dim(&a.imports, &b.imports));
    dims.insert("strings".into(), set_dim(&a.strings, &b.strings));
    let hs = hist_sim(&a.hist, &b.hist);
    dims.insert("instruction_mix".into(), json!({ "status": if (hs - 1.0).abs() < 1e-9 { "equal" } else { "different" }, "similarity": (hs * 1000.0).round() / 1000.0 }));
    // líneas normalizadas (reva-diff)
    let same_bin = std::ptr::eq(sa, sb);
    let sbs = if same_bin {
        None
    } else {
        reva_diff::side_by_side(&side(sa), va, &side(sb), vb)
    };
    match &sbs {
        Some(x) => {
            let changed = x.rows.iter().filter(|r| r.status != "same").count();
            dims.insert("normalized_code".into(), json!({ "status": if changed == 0 { "equal" } else { "different" }, "changed_rows": changed, "rows": x.rows.len() }));
        }
        None => {
            dims.insert("normalized_code".into(), json!({ "status": "unknown", "reason": "no se pudo alinear (mismo binario o arquitecturas distintas)" }));
        }
    }
    let statuses: Vec<&str> = dims.values().filter_map(|d| d["status"].as_str()).collect();
    let verdict = if statuses.contains(&"different") {
        "different"
    } else if statuses.contains(&"unknown") {
        "unknown"
    } else {
        "equivalent"
    };
    let mut lim = Vec::new();
    if verdict == "unknown" {
        lim.push(Limitation::new(
            "inconclusive",
            "ninguna dimensión difiere, pero alguna no se pudo comparar: no se afirma equivalencia",
        ));
    }
    Ok(Outcome {
        result: json!({ "a": { "file": sa.file_name, "address": format!("{va:#x}"), "name": node_name(sa, va) }, "b": { "file": sb.file_name, "address": format!("{vb:#x}"), "name": node_name(sb, vb) }, "verdict": verdict, "dimensions": dims }),
        coverage: Coverage::complete(dims_len(&statuses)),
        locations: vec![
            Location::addr(va)
                .path(sa.file_name.clone())
                .function(node_name(sa, va)),
            Location::addr(vb)
                .path(sb.file_name.clone())
                .function(node_name(sb, vb)),
        ],
        limitations: lim,
        relationships: RelationshipCoverage {
            callers: Status::Unknown,
            callees: if a.indirect + b.indirect == 0 {
                Status::Complete
            } else {
                Status::Partial
            },
            references: Status::Complete,
        },
    })
}

fn dims_len(v: &[&str]) -> u64 {
    v.len() as u64
}

/// Emparejado de funciones entre dos binarios (reva-diff).
pub fn match_functions(sa: &Session, sb: &Session, offset: usize, limit: usize) -> Outcome {
    let d = reva_diff::diff(&side(sa), &side(sb));
    let mut pairs: Vec<Value> = d.changed.iter().chain(d.identical.iter()).map(|p| json!({ "a": p.a, "b": p.b, "method": p.how, "similarity": p.similarity, "changed": p.changed })).collect();
    pairs.sort_by(|x, y| x["a"]["addr"].as_str().cmp(&y["a"]["addr"].as_str()));
    let total = pairs.len();
    let page: Vec<Value> = pairs.into_iter().skip(offset).take(limit).collect();
    let n = page.len() as u64;
    Outcome {
        result: json!({ "summary": d.summary, "pairs": page, "unmatched_a": d.removed.len(), "unmatched_b": d.added.len() }),
        coverage: Coverage::page(offset as u64, n, total as u64),
        locations: vec![],
        limitations: vec![Limitation::new(
            "heuristic_matching",
            "el emparejado por firma/parecido es heurístico (ver `method` y `similarity`)",
        )],
        relationships: RelationshipCoverage::default(),
    }
}

/// Cambios de comportamiento entre versiones: funciones cambiadas que tocan
/// APIs sensibles, imports y strings nuevos/eliminados.
pub fn find_changed_behavior(sa: &Session, sb: &Session, max: usize) -> Outcome {
    let d = reva_diff::diff(&side(sa), &side(sb));
    let cat = |n: &str| -> Option<&'static str> {
        let l = n.to_ascii_lowercase();
        Some(
            if [
                "socket", "connect", "send", "recv", "url", "http", "curl", "nsurl", "wininet",
                "winhttp",
            ]
            .iter()
            .any(|k| l.contains(k))
            {
                "network"
            } else if [
                "crypt", "aes", "sha", "md5", "rsa", "seckey", "cc_", "evp_", "bcrypt",
            ]
            .iter()
            .any(|k| l.contains(k))
            {
                "crypto"
            } else if [
                "open",
                "write",
                "unlink",
                "fopen",
                "createfile",
                "nsfilemanager",
                "rename",
            ]
            .iter()
            .any(|k| l.contains(k))
            {
                "filesystem"
            } else if [
                "exec",
                "system",
                "popen",
                "fork",
                "spawn",
                "createprocess",
                "shellexecute",
                "nstask",
            ]
            .iter()
            .any(|k| l.contains(k))
            {
                "process"
            } else if [
                "ptrace",
                "sysctl",
                "isdebuggerpresent",
                "dlopen",
                "dlsym",
                "getprocaddress",
                "loadlibrary",
            ]
            .iter()
            .any(|k| l.contains(k))
            {
                "runtime_tampering"
            } else if [
                "keychain",
                "secitem",
                "regsetvalue",
                "nsuserdefaults",
                "sharedpreferences",
            ]
            .iter()
            .any(|k| l.contains(k))
            {
                "storage"
            } else {
                return None;
            },
        )
    };
    let imports_a: BTreeSet<String> = sa.p().an.stubs.iter().map(|x| x.name.clone()).collect();
    let imports_b: BTreeSet<String> = sb.p().an.stubs.iter().map(|x| x.name.clone()).collect();
    let mut changes = Vec::new();
    let mut locs = Vec::new();
    for i in imports_b.difference(&imports_a) {
        changes.push(json!({ "kind": "import_added", "name": i, "category": cat(i), "evidence": "import nuevo en b" }));
    }
    for i in imports_a.difference(&imports_b) {
        changes.push(json!({ "kind": "import_removed", "name": i, "category": cat(i), "evidence": "import ausente en b" }));
    }
    for p in d.changed.iter().take(2000) {
        let (Some(pa), Some(pb)) = (profile(sa, p.a.addr), profile(sb, p.b.addr)) else {
            continue;
        };
        let new_calls: Vec<&String> = pb.callees.difference(&pa.callees).collect();
        let gone_calls: Vec<&String> = pa.callees.difference(&pb.callees).collect();
        let new_strings: Vec<&String> = pb.strings.difference(&pa.strings).collect();
        let sensitive: BTreeSet<&str> = new_calls
            .iter()
            .chain(gone_calls.iter())
            .filter_map(|n| cat(n))
            .collect();
        if sensitive.is_empty() && new_strings.is_empty() && new_calls.is_empty() {
            continue;
        }
        locs.push(
            Location::addr(p.b.addr)
                .path(sb.file_name.clone())
                .function(p.b.name.clone())
                .fact(format!("función cambiada (similitud {:.2})", p.similarity)),
        );
        changes.push(json!({
            "kind": "function_changed", "a": p.a, "b": p.b, "similarity": p.similarity, "match_method": p.how,
            "calls_added": new_calls, "calls_removed": gone_calls, "strings_added": new_strings.iter().take(20).collect::<Vec<_>>(),
            "categories": sensitive, "score": sensitive.len() * 10 + new_calls.len() + new_strings.len(),
        }));
    }
    for f in d.added.iter().take(500) {
        if let Some(pb) = profile(sb, f.addr) {
            let cats: BTreeSet<&str> = pb.callees.iter().filter_map(|n| cat(n)).collect();
            if !cats.is_empty() {
                changes.push(json!({ "kind": "function_added", "b": f, "categories": cats, "calls": pb.callees.iter().take(30).collect::<Vec<_>>(), "score": cats.len() * 8 }));
                locs.push(
                    Location::addr(f.addr)
                        .path(sb.file_name.clone())
                        .function(f.name.clone())
                        .fact("función nueva con APIs sensibles"),
                );
            }
        }
    }
    for st in d
        .strings_added
        .iter()
        .filter(|s| {
            matches!(
                s.category.as_str(),
                "url" | "ip" | "path" | "command" | "domain"
            )
        })
        .take(200)
    {
        changes.push(json!({ "kind": "string_added", "value": st.value, "category": st.category, "address": format!("{:#x}", st.addr) }));
    }
    changes.sort_by(|x, y| {
        y["score"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&x["score"].as_u64().unwrap_or(0))
    });
    let total = changes.len();
    changes.truncate(max);
    Outcome {
        result: json!({ "a": sa.file_name, "b": sb.file_name, "summary": d.summary, "changes": changes, "total_changes": total }),
        coverage: if total > max {
            Coverage::page(0, max as u64, total as u64)
        } else {
            Coverage::complete(total as u64)
        },
        locations: locs.into_iter().take(300).collect(),
        limitations: vec![
            Limitation::new(
                "heuristic_categories",
                "las categorías se asignan por nombre de import/función",
            ),
            Limitation::new(
                "heuristic_matching",
                "el emparejado de funciones es heurístico",
            ),
        ],
        relationships: RelationshipCoverage {
            callers: Status::Unknown,
            callees: Status::Partial,
            references: Status::Partial,
        },
    }
}

/// Diferencia estructural entre dos JSON (claves y listas por identidad).
pub fn json_diff(a: &Value, b: &Value, path: &str, out: &mut Vec<Value>, max: usize) {
    if out.len() >= max {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, va) in x {
                let p = format!("{path}/{k}");
                match y.get(k) {
                    Some(vb) => json_diff(va, vb, &p, out, max),
                    None => out.push(json!({ "path": p, "change": "removed", "a": short(va) })),
                }
            }
            for (k, vb) in y {
                if !x.contains_key(k) {
                    out.push(
                        json!({ "path": format!("{path}/{k}"), "change": "added", "b": short(vb) }),
                    );
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            let key = |v: &Value| -> String {
                for k in [
                    "name", "path", "id", "module", "selector", "channel", "symbol", "dll", "url",
                ] {
                    if let Some(s) = v.get(k).and_then(Value::as_str) {
                        return s.to_string();
                    }
                }
                reva_core::evidence::canonical_json(v)
            };
            let ka: BTreeMap<String, &Value> = x.iter().map(|v| (key(v), v)).collect();
            let kb: BTreeMap<String, &Value> = y.iter().map(|v| (key(v), v)).collect();
            for (k, v) in &ka {
                match kb.get(k) {
                    None => out.push(json!({ "path": format!("{path}[{k}]"), "change": "removed", "a": short(v) })),
                    Some(w) => json_diff(v, w, &format!("{path}[{k}]"), out, max),
                }
            }
            for (k, v) in &kb {
                if !ka.contains_key(k) {
                    out.push(
                        json!({ "path": format!("{path}[{k}]"), "change": "added", "b": short(v) }),
                    );
                }
            }
        }
        _ if a != b => {
            out.push(json!({ "path": path, "change": "modified", "a": short(a), "b": short(b) }))
        }
        _ => {}
    }
}

fn short(v: &Value) -> Value {
    let s = v.to_string();
    if s.len() > 300 {
        json!(format!("{}…", s.chars().take(300).collect::<String>()))
    } else {
        v.clone()
    }
}

/// Compara dos artefactos con el inspector adecuado (o hash si no hay).
pub fn compare_artifacts(
    a: &std::path::Path,
    b: &std::path::Path,
    kind: Option<&str>,
    max: usize,
) -> Result<Outcome, String> {
    let ra = reva_inspect::inspect_path(a, kind)?;
    let rb = reva_inspect::inspect_path(b, kind.or(Some(ra.kind.as_str())))?;
    let mut diffs = Vec::new();
    json_diff(&ra.data, &rb.data, "", &mut diffs, max);
    let ha = std::fs::read(a)
        .ok()
        .map(|x| reva_artifacts::util::sha256(&x));
    let hb = std::fs::read(b)
        .ok()
        .map(|x| reva_artifacts::util::sha256(&x));
    let mut lim: Vec<Limitation> = ra
        .limitations
        .iter()
        .chain(rb.limitations.iter())
        .cloned()
        .collect();
    if diffs.len() >= max {
        lim.push(Limitation::new(
            "truncated",
            format!("se muestran {max} diferencias"),
        ));
    }
    if ra.kind != rb.kind {
        lim.push(Limitation::new(
            "kind_mismatch",
            format!("formatos distintos: {} vs {}", ra.kind, rb.kind),
        ));
    }
    let n = diffs.len() as u64;
    Ok(Outcome {
        result: json!({ "a": { "path": a.to_string_lossy(), "kind": ra.kind, "summary": ra.summary, "sha256": ha }, "b": { "path": b.to_string_lossy(), "kind": rb.kind, "summary": rb.summary, "sha256": hb }, "identical_bytes": ha.is_some() && ha == hb, "differences": diffs }),
        coverage: if n as usize >= max {
            Coverage::page(0, n, n + 1)
        } else {
            Coverage::complete(n)
        },
        locations: vec![
            Location::file(a.to_string_lossy().into_owned()),
            Location::file(b.to_string_lossy().into_owned()),
        ],
        limitations: lim,
        relationships: RelationshipCoverage::default(),
    })
}
