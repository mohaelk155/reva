//! Desconocidos residuales: lo que el análisis no pudo determinar.

use crate::graph::unresolved_indirect;
use crate::Outcome;
use reva_core::evidence::{Coverage, Limitation, Location, RelationshipCoverage};
use reva_engine::Session;
use serde_json::{json, Value};

pub fn residual_unknowns(s: &Session, ledger: &[Value], max: usize) -> Outcome {
    let p = s.p();
    let a = &p.an;
    let mut items: Vec<Value> = Vec::new();
    let mut locs = Vec::new();
    let unnamed = a
        .functions
        .iter()
        .filter(|f| f.name.starts_with("sub_"))
        .count();
    if unnamed > 0 {
        items.push(json!({ "kind": "unnamed_functions", "count": unnamed, "total": a.functions.len(), "next": "reva_trace_feature / reva_analyze_function para darles nombre (reva_rename)" }));
    }
    let mut indirect = 0usize;
    for f in &a.functions {
        let v = unresolved_indirect(s, f);
        if !v.is_empty() {
            indirect += v.len();
            if locs.len() < max {
                locs.push(Location::addr(v[0]).function(f.name.clone()).fact(format!(
                    "{} llamadas/saltos indirectos sin resolver",
                    v.len()
                )));
            }
        }
    }
    if indirect > 0 {
        items.push(json!({ "kind": "unresolved_indirect_calls", "count": indirect, "next": "reva_emulate / reva_trace_native_values en los sitios señalados" }));
    }
    let heuristic_jt = a
        .functions
        .iter()
        .flat_map(|f| f.jump_tables.iter())
        .filter(|j| !j.bounded)
        .count();
    if heuristic_jt > 0 {
        items.push(json!({ "kind": "unbounded_jump_tables", "count": heuristic_jt }));
    }
    let unresolved_msgsend = a
        .msgsends
        .iter()
        .filter(|m| {
            serde_json::to_value(m)
                .ok()
                .is_some_and(|v| v["imp"].is_null())
        })
        .count();
    if unresolved_msgsend > 0 {
        items.push(json!({ "kind": "unresolved_objc_messages", "count": unresolved_msgsend, "next": "receptores dinámicos: confirmar con emulación o captura" }));
    }
    let cov = serde_json::to_value(&a.coverage).unwrap_or(Value::Null);
    items.push(json!({ "kind": "code_coverage", "detail": cov }));
    // Evidencias del ledger con cobertura no completa o limitaciones
    let mut from_ledger = Vec::new();
    for e in ledger {
        let st = e["coverage"]["status"].as_str().unwrap_or("unknown");
        let lims = e["limitations"].as_array().map_or(0, Vec::len);
        if st != "complete" || lims > 0 {
            from_ledger.push(json!({ "evidence_id": e["evidence_id"], "operation": e["operation"], "coverage": st, "limitations": e["limitations"] }));
        }
    }
    if !from_ledger.is_empty() {
        items.push(json!({ "kind": "evidence_with_gaps", "items": from_ledger }));
    }
    let n = items.len() as u64;
    Outcome {
        result: json!({ "file": s.file_name, "unknowns": items }),
        coverage: Coverage::complete(n),
        locations: locs,
        limitations: vec![Limitation::new("static_view", "se enumeran desconocidos del análisis estático y de la sesión; lo dinámico requiere captura")],
        relationships: RelationshipCoverage::default(),
    }
}
