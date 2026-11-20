//! `reva mcp [binario]`: servidor MCP (Model Context Protocol) por stdio para que
//! un asistente (Claude Desktop, Claude Code…) consulte el binario directamente:
//! funciones, desensamblado, xrefs, strings, clases, ANALIZAR TODO, emulación…
//!
//! Configuración (Claude Desktop / Claude Code):
//! ```json
//! { "mcpServers": { "reva": { "command": "reva", "args": ["mcp", "/ruta/al/binario"] } } }
//! ```

// `valor["clave"]` de serde_json no hace panic al leer (devuelve Null); aquí solo se lee.
#![allow(clippy::indexing_slicing)]

use crate::R;
use reva_engine::{rpc, Session};
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn tools() -> Value {
    let s = |props: Value, req: &[&str]| json!({ "type": "object", "properties": props, "required": req });
    let target = json!({ "type": "string", "description": "Nombre (_main, -[Clase sel], sub_…) o dirección 0x…" });
    json!([
        { "name": "reva_open", "description": "Abre (y analiza) un binario Mach-O / dylib / fat. Necesario si el servidor arrancó sin fichero.", "inputSchema": s(json!({ "path": { "type": "string" }, "arch": { "type": "string" } }), &["path"]) },
        { "name": "reva_info", "description": "Resumen del binario abierto: fichero, arquitectura, tipo, entry, nº de funciones/strings/clases.", "inputSchema": s(json!({}), &[]) },
        { "name": "reva_functions", "description": "Lista funciones (dirección, tamaño, nombre). Filtra por texto en el nombre.", "inputSchema": s(json!({ "filter": { "type": "string" }, "limit": { "type": "integer", "default": 200 }, "offset": { "type": "integer", "default": 0 } }), &[]) },
        { "name": "reva_function", "description": "Detalle de una función: bloques, llamadas, y su desensamblado ARM64 con comentarios (strings, selectores, destinos resueltos).", "inputSchema": s(json!({ "target": target, "max_lines": { "type": "integer", "default": 400 } }), &["target"]) },
        { "name": "reva_xrefs", "description": "Referencias hacia (to) o desde (from) una dirección o función.", "inputSchema": s(json!({ "target": target, "direction": { "type": "string", "enum": ["to", "from"], "default": "to" } }), &["target"]) },
        { "name": "reva_strings", "description": "Strings del binario (con categoría: url, path, base64…). Filtra por texto o categoría.", "inputSchema": s(json!({ "filter": { "type": "string" }, "category": { "type": "string" }, "limit": { "type": "integer", "default": 200 } }), &[]) },
        { "name": "reva_classes", "description": "Clases y categorías ObjC con sus métodos (+/-), IMPs e ivars.", "inputSchema": s(json!({ "filter": { "type": "string" } }), &[]) },
        { "name": "reva_decompile", "description": "Decompila a pseudo-C (ARM64) la función que contiene target: if/while/switch, llamadas con argumentos, strings y [objc mensajes].", "inputSchema": s(json!({ "target": target }), &["target"]) },
        { "name": "reva_swift", "description": "Tipos Swift (class/struct/enum) con campos, vtable, protocolos y conformidades, más su declaración legible.", "inputSchema": s(json!({ "filter": { "type": "string" } }), &[]) },
        { "name": "reva_demangle", "description": "Desenmaraña símbolos Swift, C++ (Itanium), MSVC o Rust.", "inputSchema": s(json!({ "names": { "type": "array", "items": { "type": "string" } } }), &["names"]) },
        { "name": "reva_search", "description": "Búsqueda global (funciones, métodos, strings, imports, clases).", "inputSchema": s(json!({ "query": { "type": "string" }, "limit": { "type": "integer", "default": 50 } }), &["query"]) },
        { "name": "reva_read", "description": "Lee bytes (hex) de una dirección.", "inputSchema": s(json!({ "target": target, "size": { "type": "integer", "default": 64 } }), &["target"]) },
        { "name": "reva_audit", "description": "ANALIZAR TODO: 14 etapas (cripto, red, persistencia, anti-debug, ofuscación…) con hallazgos y puntuación de dificultad. Devuelve resumen y hallazgos de gravedad ≥ min_severity.", "inputSchema": s(json!({ "min_severity": { "type": "string", "enum": ["info", "low", "medium", "high"], "default": "low" } }), &[]) },
        { "name": "reva_emulate", "description": "Emula una función ARM64 con argumentos (enteros, \"texto\", hex:.., buf:N) o, con call_site, la llamada de una instrucción BL con sus argumentos reales. Devuelve x0, texto en memoria escrita, llamadas y traza.", "inputSchema": s(json!({ "target": target, "args": { "type": "array", "items": {} }, "call_site": { "type": "boolean", "default": false }, "max_steps": { "type": "integer", "default": 2000000 } }), &["target"]) },
        { "name": "reva_rename", "description": "Renombra una dirección/función (se guarda en la base de datos de Reva).", "inputSchema": s(json!({ "target": target, "name": { "type": "string" } }), &["target", "name"]) },
        { "name": "reva_comment", "description": "Pone un comentario en una dirección (vacío = quitar).", "inputSchema": s(json!({ "target": target, "text": { "type": "string" } }), &["target", "text"]) }
    ])
}

fn resolve(s: &Session, t: &str) -> R<u64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).map_err(|_| format!("dirección inválida: {t}"));
    }
    rpc::call(s, "resolve", &json!({ "name": t }))?
        .as_u64()
        .ok_or_else(|| format!("no existe: {t}"))
}

fn arg_str<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str)
}

fn arg_u64(a: &Value, k: &str, d: u64) -> u64 {
    a.get(k).and_then(Value::as_u64).unwrap_or(d)
}

fn hexify(v: &mut Value) {
    // Direcciones como "0x…": más legibles para el modelo.
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if matches!(
                    k.as_str(),
                    "start"
                        | "end"
                        | "ea"
                        | "frm"
                        | "to"
                        | "imp"
                        | "entry"
                        | "min_ea"
                        | "max_ea"
                        | "target"
                        | "thunk_to"
                ) {
                    if let Some(n) = x.as_u64() {
                        *x = json!(format!("{n:#x}"));
                        continue;
                    }
                }
                hexify(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(hexify),
        _ => {}
    }
}

fn call_tool(sess: &mut Option<Session>, name: &str, a: &Value) -> R<Value> {
    if name == "reva_open" {
        let path = arg_str(a, "path").ok_or("falta path")?;
        let s = Session::open_persistent(
            std::path::Path::new(path),
            arg_str(a, "arch"),
            Session::default_db(),
        )?;
        let info = rpc::call(&s, "info", &json!({}))?;
        *sess = Some(s);
        return Ok(info);
    }
    let s = sess
        .as_mut()
        .ok_or("no hay binario abierto: usa reva_open con la ruta")?;
    let filter = arg_str(a, "filter").map(str::to_lowercase);
    Ok(match name {
        "reva_info" => rpc::call(s, "info", &json!({}))?,
        "reva_functions" => {
            let all = rpc::call(s, "functions", &json!({}))?;
            let items: Vec<Value> = all
                .as_array()
                .map(|v| {
                    v.iter()
                        .filter(|f| {
                            filter.as_ref().is_none_or(|q| {
                                f["name"].as_str().unwrap_or("").to_lowercase().contains(q)
                            })
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let (off, lim) = (
                arg_u64(a, "offset", 0) as usize,
                arg_u64(a, "limit", 200) as usize,
            );
            json!({ "total": items.len(), "items": items.into_iter().skip(off).take(lim).collect::<Vec<_>>() })
        }
        "reva_function" => {
            let ea = resolve(s, arg_str(a, "target").ok_or("falta target")?)?;
            let mut d = rpc::call(s, "func", &json!({ "ea": ea }))?;
            if d.is_null() {
                return Err(format!("{ea:#x} no está en ninguna función"));
            }
            let lines = rpc::call(s, "disasm", &json!({ "ea": ea }))?;
            let max = arg_u64(a, "max_lines", 400) as usize;
            let text: Vec<String> = lines
                .as_array()
                .map(|v| {
                    v.iter()
                        .take(max)
                        .map(|l| {
                            let lb = l
                                .get("label")
                                .and_then(Value::as_str)
                                .filter(|x| !x.is_empty())
                                .map(|x| format!("{x}:\n"))
                                .unwrap_or_default();
                            format!(
                                "{lb}  {:#x}  {}",
                                l["ea"].as_u64().unwrap_or(0),
                                l["text"].as_str().unwrap_or("")
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            if let Some(o) = d.as_object_mut() {
                o.remove("blocks");
                o.insert("disasm".into(), json!(text.join("\n")));
            }
            d
        }
        "reva_xrefs" => {
            let ea = resolve(s, arg_str(a, "target").ok_or("falta target")?)?;
            let dir = if arg_str(a, "direction") == Some("from") {
                "xrefs_from"
            } else {
                "xrefs_to"
            };
            let mut v = rpc::call(s, dir, &json!({ "ea": ea }))?;
            if let Some(arr) = v.as_array_mut() {
                for x in arr.iter_mut() {
                    let f = x["frm"].as_u64().unwrap_or(0);
                    if let Ok(d) = rpc::call(s, "describe", &json!({ "ea": f })) {
                        x["from_desc"] = d;
                    }
                }
            }
            v
        }
        "reva_strings" => {
            let all = rpc::call(s, "strings", &json!({}))?;
            let cat = arg_str(a, "category");
            let lim = arg_u64(a, "limit", 200) as usize;
            let items: Vec<Value> = all
                .as_array()
                .map(|v| {
                    v.iter()
                        .filter(|x| {
                            filter.as_ref().is_none_or(|q| {
                                x["value"].as_str().unwrap_or("").to_lowercase().contains(q)
                            })
                        })
                        .filter(|x| cat.is_none_or(|c| x["category"].as_str() == Some(c)))
                        .filter(|x| {
                            !matches!(
                                x["kind"].as_str(),
                                Some("objcmethname" | "objcclassname" | "objcmethtype")
                            )
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            json!({ "total": items.len(), "items": items.into_iter().take(lim).collect::<Vec<_>>() })
        }
        "reva_classes" => {
            let all = rpc::call(s, "classes", &json!({}))?;
            json!(all
                .as_array()
                .map(|v| v
                    .iter()
                    .filter(|c| filter.as_ref().is_none_or(|q| c["name"]
                        .as_str()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(q)))
                    .cloned()
                    .collect::<Vec<_>>())
                .unwrap_or_default())
        }
        "reva_decompile" => {
            let ea = resolve(s, arg_str(a, "target").unwrap_or(""))?;
            let d = rpc::call(s, "decompile", &json!({ "ea": ea }))?;
            let text: Vec<&str> = d["lines"]
                .as_array()
                .map(|v| v.iter().filter_map(|l| l["text"].as_str()).collect())
                .unwrap_or_default();
            json!({ "function": format!("{:#x}", d["function"].as_u64().unwrap_or(0)), "signature": d["signature"], "code": text.join("\n"), "warnings": d["warnings"] })
        }
        "reva_swift" => {
            let mut all = rpc::call(s, "swift", &json!({}))?;
            if let (Some(q), Some(types)) = (
                filter.as_ref(),
                all.get_mut("types").and_then(Value::as_array_mut),
            ) {
                types.retain(|t| {
                    t["full_name"]
                        .as_str()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(q)
                });
            }
            all
        }
        "reva_demangle" => json!(a
            .get("names")
            .and_then(Value::as_array)
            .map(|v| v
                .iter()
                .filter_map(Value::as_str)
                .map(|n| json!({ "name": n, "demangled": reva_analysis::demangle::demangle(n) }))
                .collect::<Vec<_>>())
            .unwrap_or_default()),
        "reva_search" => rpc::call(
            s,
            "search",
            &json!({ "query": arg_str(a, "query").unwrap_or(""), "limit": arg_u64(a, "limit", 50) }),
        )?,
        "reva_read" => {
            let ea = resolve(s, arg_str(a, "target").ok_or("falta target")?)?;
            json!({ "address": format!("{ea:#x}"), "hex": rpc::call(s, "read", &json!({ "ea": ea, "size": arg_u64(a, "size", 64).min(65536) }))? })
        }
        "reva_audit" => {
            let r = rpc::call(s, "audit", &json!({}))?;
            let min = match arg_str(a, "min_severity").unwrap_or("low") {
                "info" => 0,
                "medium" => 2,
                "high" => 3,
                _ => 1,
            };
            let rank = |x: &str| match x {
                "high" => 3,
                "medium" => 2,
                "low" => 1,
                _ => 0,
            };
            let findings: Vec<Value> = r["stages"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|st| st["findings"].as_array().cloned().unwrap_or_default())
                .filter(|f| rank(f["severity"].as_str().unwrap_or("")) >= min)
                .map(|f| json!({ "id": f["id"], "severity": f["severity"], "confidence": f["confidence"], "title": f["title"], "detail": f["detail"], "address": f["address"], "evidence": f["evidence"].as_array().map(|e| e.iter().take(8).cloned().collect::<Vec<_>>()), "undo": f["undo"] }))
                .collect();
            json!({ "summary": r["summary"], "score": r["score"], "findings": findings })
        }
        "reva_emulate" => {
            let ea = resolve(s, arg_str(a, "target").ok_or("falta target")?)?;
            let mut p = json!({ "ea": ea, "max_steps": arg_u64(a, "max_steps", 2_000_000) });
            let call_site = a.get("call_site").and_then(Value::as_bool).unwrap_or(false);
            if let (false, Some(args), Some(o)) = (call_site, a.get("args"), p.as_object_mut()) {
                o.insert("args".into(), args.clone());
            }
            let mut r = rpc::call(s, if call_site { "emulate_call" } else { "emulate" }, &p)?;
            if let Some(o) = r.as_object_mut() {
                o.remove("registers");
                if let Some(t) = o.get_mut("trace").and_then(Value::as_array_mut) {
                    let n = t.len();
                    t.drain(..n.saturating_sub(20));
                }
            }
            r
        }
        "reva_rename" => {
            let ea = resolve(s, arg_str(a, "target").ok_or("falta target")?)?;
            rpc::call_mut(
                s,
                "set_name",
                &json!({ "ea": ea, "name": arg_str(a, "name").unwrap_or("") }),
            )?
        }
        "reva_comment" => {
            let ea = resolve(s, arg_str(a, "target").ok_or("falta target")?)?;
            rpc::call_mut(
                s,
                "set_cmt",
                &json!({ "ea": ea, "text": arg_str(a, "text").unwrap_or("") }),
            )?
        }
        other => return Err(format!("herramienta desconocida: {other}")),
    })
}

/// Bucle del servidor (JSON-RPC 2.0 por líneas en stdin/stdout).
pub fn serve(file: Option<&std::path::Path>, arch: Option<&str>) -> R<()> {
    let mut sess = match file {
        Some(f) => Some(Session::open_persistent(f, arch, Session::default_db())?),
        None => None,
    };
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            let _ = writeln!(
                out,
                "{}",
                json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "JSON inválido" } })
            );
            continue;
        };
        let Some(id) = msg.get("id").cloned() else {
            continue;
        }; // notificaciones
        let method = msg["method"].as_str().unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let reply = match method {
            "initialize" => json!({ "jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "reva", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Reva: análisis de binarios Mach-O (iOS/macOS). Usa reva_info para empezar, reva_function para leer código, reva_xrefs para seguir referencias y reva_audit para un informe completo."
            }}),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": tools() } }),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match call_tool(&mut sess, name, &args) {
                    Ok(mut v) => {
                        hexify(&mut v);
                        let text = serde_json::to_string_pretty(&v).unwrap_or_default();
                        json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": text }] } })
                    }
                    Err(e) => {
                        json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": e }], "isError": true } })
                    }
                }
            }
            _ => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("método no soportado: {method}") } })
            }
        };
        writeln!(out, "{reply}").map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}
