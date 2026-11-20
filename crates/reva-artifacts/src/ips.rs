//! Informes de crash de Apple (.ips, formato JSON de iOS 15+/macOS 12+):
//! metadatos, hilos, imágenes, registros y clase del crash.

use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    let head = i.bytes.get(..i.bytes.len().min(4096)).unwrap_or(&[]);
    head.starts_with(b"{")
        && (crate::util::find(head, b"\"bug_type\"").is_some()
            || crate::util::find(head, b"\"incident_id\"").is_some())
}

/// Clasificación del crash a partir de excepción/señal/terminación.
fn classify(body: &Value) -> (String, String) {
    let ex = &body["exception"];
    let ty = ex["type"].as_str().unwrap_or("");
    let sig = ex["signal"].as_str().unwrap_or("");
    let term = body["termination"]["indicator"].as_str().unwrap_or("");
    let code = body["termination"]["code"].as_u64().unwrap_or(0);
    let (class, why) = match (ty, sig) {
        _ if code == 0x8bad_f00d => ("watchdog", "el sistema mató la app por no responder (0x8badf00d)"),
        _ if term.contains("Namespace SPRINGBOARD") && code == 0xdead_10cc => ("deadlock", "recursos bloqueados al suspender (0xdead10cc)"),
        ("EXC_BAD_ACCESS", _) => ("memory_access", "acceso a memoria inválida (puntero colgante, nil, desbordamiento)"),
        ("EXC_BREAKPOINT", _) => ("trap", "trap de runtime (error de Swift: unwrap de nil, índice fuera de rango, overflow) o __builtin_trap"),
        ("EXC_CRASH", "SIGABRT") => ("abort", "abort(): excepción no capturada (NSException/C++) o assert"),
        ("EXC_CRASH", "SIGKILL") => ("killed", "proceso matado por el sistema (memoria, watchdog, firma)"),
        ("EXC_BAD_INSTRUCTION", _) => ("illegal_instruction", "instrucción inválida"),
        ("EXC_ARITHMETIC", _) => ("arithmetic", "error aritmético (división por cero)"),
        ("EXC_GUARD", _) => ("guard", "violación de recurso protegido (descriptor/puerto Mach)"),
        ("EXC_RESOURCE", _) => ("resource", "límite de recursos excedido (CPU, memoria, wakeups)"),
        _ => ("unknown", "clase no reconocida"),
    };
    (class.into(), why.into())
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let text = String::from_utf8_lossy(&i.bytes);
    // Línea 1: cabecera JSON; resto: cuerpo JSON.
    let (head_txt, body_txt) = text.split_once('\n').unwrap_or((&text, ""));
    let header: Value = serde_json::from_str(head_txt.trim())
        .map_err(|e| format!("cabecera .ips no es JSON: {e}"))?;
    let mut rep = Report::new("ips_crash", "", Value::Null);
    let body: Value = match serde_json::from_str(body_txt.trim()) {
        Ok(v) => v,
        Err(e) => {
            rep = rep.limit(
                "legacy_body",
                format!("el cuerpo no es JSON (formato de crash antiguo o truncado): {e}"),
            );
            Value::Null
        }
    };
    let images: Vec<Value> = body["usedImages"]
        .as_array()
        .map(|a| a.iter().map(|im| json!({ "name": im["name"], "path": im["path"], "base": im["base"].as_u64().map(|b| format!("{b:#x}")), "size": im["size"], "uuid": im["uuid"], "arch": im["arch"] })).collect())
        .unwrap_or_default();
    let faulting = body["faultingThread"].as_u64();
    let threads: Vec<Value> = body["threads"]
        .as_array()
        .map(|ts| {
            ts.iter()
                .enumerate()
                .map(|(k, t)| {
                    let frames: Vec<Value> = t["frames"]
                        .as_array()
                        .map(|fs| {
                            fs.iter()
                                .take(64)
                                .map(|f| {
                                    let idx = f["imageIndex"].as_u64().unwrap_or(u64::MAX) as usize;
                                    let img = images.get(idx);
                                    let off = f["imageOffset"].as_u64().unwrap_or(0);
                                    let addr = img.and_then(|im| im["base"].as_str()).and_then(|b| u64::from_str_radix(b.trim_start_matches("0x"), 16).ok()).map(|b| format!("{:#x}", b + off));
                                    json!({ "image": img.map(|im| im["name"].clone()), "image_offset": format!("{off:#x}"), "address": addr, "symbol": f["symbol"], "symbol_location": f["symbolLocation"], "source": f["sourceFile"], "line": f["sourceLine"] })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    json!({ "index": k, "name": t["name"], "queue": t["queue"], "triggered": t["triggered"].as_bool().unwrap_or(Some(k as u64) == faulting), "frames": frames })
                })
                .collect()
        })
        .unwrap_or_default();
    // Registros del hilo que falla.
    let mut regs = serde_json::Map::new();
    if let Some(ts) = body["threads"].as_array().and_then(|ts| {
        ts.iter()
            .find(|t| t["triggered"].as_bool() == Some(true))
            .or_else(|| faulting.and_then(|f| ts.get(f as usize)))
    }) {
        let st = &ts["threadState"];
        if let Some(x) = st["x"].as_array() {
            for (k, v) in x.iter().enumerate() {
                if let Some(n) = v["value"].as_u64() {
                    regs.insert(format!("x{k}"), json!(format!("{n:#x}")));
                }
            }
        }
        for r in [
            "pc", "lr", "sp", "fp", "far", "esr", "cpsr", "rip", "rsp", "rbp",
        ] {
            if let Some(n) = st[r]["value"].as_u64() {
                regs.insert(r.into(), json!(format!("{n:#x}")));
            }
        }
    }
    let (class, why) = classify(&body);
    let app = header["app_name"]
        .as_str()
        .or(body["procName"].as_str())
        .unwrap_or("?")
        .to_string();
    let top = threads
        .iter()
        .find(|t| t["triggered"] == json!(true))
        .and_then(|t| t["frames"].get(0))
        .cloned();
    if let Some(t) = &top {
        let mut l = Location::file(t["image"].as_str().unwrap_or("?"))
            .fact(format!("frame 0 {}", t["symbol"].as_str().unwrap_or("")));
        l.address = t["address"].as_str().map(str::to_string);
        rep = rep.loc(l);
    }
    rep.summary = format!(
        "{app}: {} ({}) — {class}",
        body["exception"]["type"].as_str().unwrap_or("?"),
        body["exception"]["signal"].as_str().unwrap_or("?")
    );
    rep.data = json!({
        "header": { "app_name": header["app_name"], "bundle_id": header["bundleID"], "app_version": header["app_version"], "build_version": header["build_version"], "os_version": header["os_version"], "timestamp": header["timestamp"], "incident_id": header["incident_id"], "bug_type": header["bug_type"] },
        "process": { "name": body["procName"], "path": body["procPath"], "pid": body["pid"], "parent": body["parentProc"], "cpu": body["cpuType"], "model": body["modelCode"] },
        "exception": body["exception"], "termination": body["termination"], "asi": body["asi"],
        "crash_class": { "class": class, "explanation": why, "kind": "inferred" },
        "faulting_thread": faulting, "registers": regs, "threads": threads, "images": images,
    });
    rep.coverage = Coverage::complete(1);
    Ok(rep)
}
