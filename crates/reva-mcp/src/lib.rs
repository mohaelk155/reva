//! Servidor MCP de Reva: transporte stdio y HTTP (streamable HTTP, `/mcp`).
//!
//! Cada herramienta devuelve `content` (texto) y `structuredContent` con la
//! evidencia (`evidence_id`, `normalized_result`, `coverage`, `locations`,
//! `limitations`, `relationship_coverage`…). Los errores llevan `isError` y
//! `{error: {code, message, remediation: {action}}}`.
// `Value[..]` de serde_json no entra en pánico (devuelve Null).
#![allow(clippy::indexing_slicing)]

pub mod catalog;
pub mod contract;
mod extra;
pub mod http;
pub mod legacy;
pub mod prompts;
pub mod server;

use reva_core::i18n::Lang;
use serde_json::{json, Value};
use server::Server;
use std::io::{BufRead, Write};

pub const PROTOCOL: &str = "2025-06-18";

fn instructions(en: bool) -> &'static str {
    if en {
        "Reva: static analysis of native binaries (Mach-O, ELF, PE) and artifacts (APK/DEX, .NET, WASM, Electron, firmware, captures, AI models…). Start with reva_open_binary (returns session_id) or reva_inspect_artifact. Every result carries evidence (evidence_id, coverage, locations, limitations): an empty list only proves absence when coverage.status is complete. Use detail=complete for full results, offset/limit for pages, reva_guided_workflows for step lists, and reva_export_evidence_bundle to keep the evidence."
    } else {
        "Reva: análisis estático de binarios nativos (Mach-O, ELF, PE) y artefactos (APK/DEX, .NET, WASM, Electron, firmware, capturas, modelos de IA…). Empieza con reva_open_binary (devuelve session_id) o reva_inspect_artifact. Cada resultado lleva evidencia (evidence_id, coverage, locations, limitations): una lista vacía solo prueba ausencia si coverage.status es complete. Usa detail=complete para resultados completos, offset/limit para paginar, reva_guided_workflows para secuencias y reva_export_evidence_bundle para conservar la evidencia."
    }
}

/// Procesa un mensaje JSON-RPC. `None` para notificaciones.
pub fn handle(srv: &mut Server, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg["method"].as_str().unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let en = srv.lang == Lang::En;
    let ok = |r: Value| json!({ "jsonrpc": "2.0", "id": id, "result": r });
    Some(match method {
        "initialize" => ok(json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
            "capabilities": { "tools": { "listChanged": false }, "prompts": { "listChanged": false } },
            "serverInfo": { "name": "reva", "version": env!("CARGO_PKG_VERSION") },
            "instructions": instructions(en),
        })),
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({ "tools": srv.tools_list() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            ok(srv.call(name, &args))
        }
        "prompts/list" => ok(json!({ "prompts": prompts::list(en) })),
        "prompts/get" => match prompts::get(
            params["name"].as_str().unwrap_or(""),
            &params.get("arguments").cloned().unwrap_or(json!({})),
            en,
        ) {
            Ok(v) => ok(v),
            Err(e) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": e } })
            }
        },
        "resources/list" => ok(json!({ "resources": [] })),
        _ => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("método no soportado: {method}") } })
        }
    })
}

/// Servidor por stdio (JSON-RPC por líneas).
pub fn serve_stdio(
    file: Option<&std::path::Path>,
    arch: Option<&str>,
    lang: Lang,
) -> Result<(), String> {
    let mut srv = Server::new(lang);
    if let Some(f) = file {
        srv.open(f, arch, None)?;
    }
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
        match &msg {
            Value::Array(batch) => {
                let r: Vec<Value> = batch.iter().filter_map(|m| handle(&mut srv, m)).collect();
                if !r.is_empty() {
                    writeln!(out, "{}", Value::Array(r)).map_err(|e| e.to_string())?;
                }
            }
            m => {
                if let Some(r) = handle(&mut srv, m) {
                    writeln!(out, "{r}").map_err(|e| e.to_string())?;
                }
            }
        }
        out.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}
