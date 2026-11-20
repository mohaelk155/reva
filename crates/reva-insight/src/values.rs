//! Valores nativos que llegan a una función: por cada sitio de llamada,
//! (1) reconstrucción estática de los registros de argumento y (2) emulación
//! del sitio (ARM64) para obtener los valores reales.

use crate::graph::{callers, node_name, resolve_function};
use crate::Outcome;
use reva_analysis::listing::function_lines;
use reva_core::evidence::{Coverage, Limitation, Location, RelationshipCoverage, Status};
use reva_engine::Session;
use serde_json::{json, Value};

fn arg_regs(arch: reva_core::Arch) -> &'static [&'static str] {
    match arch {
        reva_core::Arch::X86_64 => &["rdi", "rsi", "rdx", "rcx", "r8", "r9"],
        reva_core::Arch::X86 => &[],
        _ => &["x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7"],
    }
}

fn writes_reg(mnem: &str, ops: &str, reg: &str) -> bool {
    let first = ops.split(',').next().unwrap_or("").trim();
    let alias = if let Some(n) = reg.strip_prefix('x') {
        format!("w{n}")
    } else {
        reg.to_string()
    };
    let e32 = match reg {
        "rdi" => "edi",
        "rsi" => "esi",
        "rdx" => "edx",
        "rcx" => "ecx",
        "r8" => "r8d",
        "r9" => "r9d",
        _ => "",
    };
    !matches!(
        mnem,
        "str"
            | "stp"
            | "stur"
            | "strb"
            | "strh"
            | "cmp"
            | "tst"
            | "cbz"
            | "cbnz"
            | "b"
            | "bl"
            | "ret"
            | "push"
            | "test"
            | "call"
    ) && (first == reg || first == alias || (!e32.is_empty() && first == e32))
}

pub fn trace_native_values(
    s: &Session,
    target: &str,
    max_sites: usize,
    emulate: bool,
) -> Result<Outcome, String> {
    let p = s.p();
    let a = &p.an;
    let tgt = resolve_function(s, target)?;
    let sites = callers(s, tgt);
    let regs = arg_regs(p.img.arch());
    let mut out = Vec::new();
    let mut locs = Vec::new();
    let mut lim = Vec::new();
    let can_emulate = matches!(
        p.img.arch(),
        reva_core::Arch::Arm64 | reva_core::Arch::Arm64e
    );
    if regs.is_empty() {
        lim.push(Limitation::new(
            "calling_convention",
            "x86 de 32 bits pasa argumentos por pila: no se reconstruyen",
        ));
    }
    if emulate && !can_emulate {
        lim.push(Limitation::new(
            "emulation_unavailable",
            "la emulación solo está disponible para ARM64",
        ));
    }
    for (caller, site) in sites.iter().take(max_sites) {
        let Some(f) = a.function(*caller) else {
            continue;
        };
        let lines = function_lines(&p.img, a, f);
        let idx = lines.iter().position(|l| l.addr == *site);
        let mut statics = serde_json::Map::new();
        if let Some(i) = idx {
            for r in regs {
                // Última escritura del registro antes de la llamada, sin cruzar otra llamada.
                let mut found = None;
                for l in lines[..i].iter().rev().take(64) {
                    if matches!(l.mnemonic.as_str(), "bl" | "blr" | "call") {
                        break;
                    }
                    if writes_reg(&l.mnemonic, &l.operands, r) {
                        found = Some(l);
                        break;
                    }
                }
                if let Some(l) = found {
                    let resolved = l.comment.clone().or_else(|| {
                        a.adrp_pairs
                            .get(&l.addr)
                            .and_then(|t| a.string_at(*t))
                            .map(|st| format!("\"{}\"", st.value))
                    });
                    statics.insert(r.to_string(), json!({ "at": format!("{:#x}", l.addr), "instruction": format!("{} {}", l.mnemonic, l.operands), "resolved": resolved, "kind": "observed" }));
                } else {
                    statics.insert(r.to_string(), json!({ "kind": "unknown", "reason": "no se asigna en el bloque antes de la llamada (parámetro entrante, valor de otra llamada o de memoria)" }));
                }
            }
        }
        let mut dynamic = Value::Null;
        if emulate && can_emulate {
            let opt = reva_emu::Options {
                max_steps: 300_000,
                trace_len: 0,
                follow_calls: false,
            };
            match reva_emu::emulate_call_site(&p.img, a, *site, &opt) {
                Some(r) => {
                    let args: Vec<Value> = r.args.iter().map(|x| json!(x)).collect();
                    dynamic = json!({ "ok": r.ok, "stop": r.stop, "registers_at_call": args, "return_x0": r.x0, "return_string": r.x0_string, "strings_written": r.strings.iter().take(20).map(|(a, s)| json!({ "address": a, "text": s })).collect::<Vec<_>>(), "kind": "inferred" });
                }
                None => {
                    dynamic = json!({ "ok": false, "kind": "unknown", "reason": "no se pudo llegar al sitio desde el inicio de la función llamante" })
                }
            }
        }
        locs.push(
            Location::addr(*site)
                .function(node_name(s, *caller))
                .fact(format!("llamada a {}", node_name(s, tgt))),
        );
        out.push(json!({ "caller": node_name(s, *caller), "call_site": format!("{site:#x}"), "static_arguments": statics, "emulation": dynamic }));
    }
    if sites.len() > max_sites {
        lim.push(Limitation::new(
            "truncated",
            format!("se analizan {max_sites} de {} sitios", sites.len()),
        ));
    }
    lim.push(Limitation::new(
        "static_callers_only",
        "solo sitios de llamada directos: llamadas indirectas o por puntero no se incluyen",
    ));
    let n = out.len() as u64;
    Ok(Outcome {
        result: json!({ "target": { "address": format!("{tgt:#x}"), "name": node_name(s, tgt) }, "call_sites": out, "total_sites": sites.len() }),
        coverage: if sites.len() > max_sites {
            Coverage::page(0, n, sites.len() as u64)
        } else {
            Coverage::complete(n).with_note("sitios directos")
        },
        locations: locs,
        limitations: lim,
        relationships: RelationshipCoverage {
            callers: Status::Partial,
            callees: Status::Unknown,
            references: Status::Unknown,
        },
    })
}
