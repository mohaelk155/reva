//! Contrato de respuesta: contenido de texto + `structuredContent` con la
//! evidencia; errores tipados con remedio.

use reva_core::evidence::{Coverage, Evidence};
use serde_json::{json, Value};

/// Códigos de error del contrato.
pub const CODES: &[(&str, &str)] = &[
    ("invalid_request", "fix_arguments"),
    ("capability_unavailable", "use_alternative_tool"),
    ("resource_constraint", "narrow_request"),
    ("evidence_integrity_mismatch", "rerun_operation"),
    ("provider_missing", "install_provider"),
];

/// Clasifica un mensaje de error ("código: mensaje" o texto libre).
pub fn classify(msg: &str) -> (&'static str, String) {
    for (c, _) in CODES {
        if let Some(rest) = msg.strip_prefix(c).and_then(|r| r.strip_prefix(':')) {
            return (c, rest.trim().to_string());
        }
    }
    let l = msg.to_lowercase();
    let code = if l.contains("no está instalado") || l.contains("not installed") {
        "provider_missing"
    } else if l.contains("solo está disponible")
        || l.contains("no soporta")
        || l.contains("unsupported")
        || l.contains("necesita un script")
    {
        "capability_unavailable"
    } else if l.contains("límite") || l.contains("demasiado") || l.contains("timeout") {
        "resource_constraint"
    } else {
        "invalid_request"
    };
    (code, msg.to_string())
}

pub fn error_result(msg: &str) -> Value {
    let (code, message) = classify(msg);
    let action = CODES
        .iter()
        .find(|c| c.0 == code)
        .map_or("fix_arguments", |c| c.1);
    let err = json!({ "error": { "code": code, "message": message, "remediation": { "action": action } } });
    json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&err).unwrap_or_default() }], "structuredContent": err, "isError": true })
}

/// Vista de la evidencia en `structuredContent` (todos los campos del contrato).
pub fn structured(ev: &Evidence) -> Value {
    serde_json::to_value(ev).unwrap_or(Value::Null)
}

/// Recorta un resultado para `detail: summary`. Devuelve (recortado, ¿se recortó?).
pub fn summarize(v: &Value, max_items: usize, max_str: usize, depth: usize) -> (Value, bool) {
    match v {
        Value::Array(a) => {
            let mut cut = a.len() > max_items;
            let mut out: Vec<Value> = a
                .iter()
                .take(max_items)
                .map(|x| {
                    let (y, c) = summarize(x, max_items, max_str, depth + 1);
                    cut |= c;
                    y
                })
                .collect();
            if a.len() > max_items {
                out.push(json!({ "_truncated": a.len() - max_items }));
            }
            (Value::Array(out), cut)
        }
        Value::Object(m) => {
            let mut cut = false;
            let o = m
                .iter()
                .map(|(k, x)| {
                    if depth > 6 {
                        cut = true;
                        return (k.clone(), json!("…"));
                    }
                    let (y, c) = summarize(x, max_items, max_str, depth + 1);
                    cut |= c;
                    (k.clone(), y)
                })
                .collect();
            (Value::Object(o), cut)
        }
        Value::String(s) if s.chars().count() > max_str => (
            json!(format!(
                "{}… [{} chars]",
                s.chars().take(max_str).collect::<String>(),
                s.chars().count()
            )),
            true,
        ),
        x => (x.clone(), false),
    }
}

/// Página de una lista.
pub fn page(items: Vec<Value>, offset: usize, limit: usize) -> (Vec<Value>, Coverage) {
    let total = items.len();
    let p: Vec<Value> = items.into_iter().skip(offset).take(limit).collect();
    let n = p.len() as u64;
    (p, Coverage::page(offset as u64, n, total as u64))
}

pub fn text_of(summary: &str, v: &Value, max: usize) -> String {
    let j = serde_json::to_string_pretty(v).unwrap_or_default();
    let j = if j.len() > max {
        format!(
            "{}\n… (recortado; usa detail=complete o reva_get_evidence_bundle)",
            j.chars().take(max).collect::<String>()
        )
    } else {
        j
    };
    if summary.is_empty() {
        j
    } else {
        format!("{summary}\n\n{j}")
    }
}
