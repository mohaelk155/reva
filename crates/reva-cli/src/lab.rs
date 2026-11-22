//! Comandos en vivo, backends y laboratorio. Pasan por el mismo despacho que
//! el servidor MCP (misma lógica, mismas evidencias).
// `Value[..]` de serde_json no entra en pánico (devuelve Null).
#![allow(clippy::indexing_slicing)]

use crate::{print_json, R};
use reva_core::i18n::Lang;
use reva_mcp::server::Server;
use serde_json::{json, Value};
use std::path::Path;

fn server() -> Server {
    let lang = if reva_core::i18n::is_en() { Lang::En } else { Lang::Es };
    Server::new(lang)
}

/// Ejecuta una herramienta y la muestra (resumen + resultado, o JSON completo).
pub fn tool(name: &str, mut args: Value, json_out: bool, full: bool) -> R<()> {
    tool_with(&mut server(), name, &mut args, json_out, full)
}

pub fn tool_with(srv: &mut Server, name: &str, args: &mut Value, json_out: bool, full: bool) -> R<()> {
    args["detail"] = json!("complete");
    let r = srv.call(name, args);
    let sc = &r["structuredContent"];
    if r["isError"] == json!(true) {
        let e = &sc["error"];
        return Err(format!(
            "{} [{}]{}",
            e["message"].as_str().unwrap_or("error"),
            e["code"].as_str().unwrap_or(""),
            e["remediation"]["hint"].as_str().map(|h| format!(" — {h}")).unwrap_or_default()
        ));
    }
    if json_out {
        return print_json(sc);
    }
    let text = r["content"][0]["text"].as_str().unwrap_or("");
    let summary = text.lines().next().unwrap_or("");
    outln!("{summary}");
    if let Some(n) = sc["coverage"]["note"].as_str() {
        outln!("cobertura: {} ({n})", sc["coverage"]["status"].as_str().unwrap_or(""));
    }
    for l in sc["limitations"].as_array().into_iter().flatten() {
        outln!("  límite [{}]: {}", l["code"].as_str().unwrap_or(""), l["message"].as_str().unwrap_or(""));
    }
    outln!("evidencia: {}", sc["evidence_id"].as_str().unwrap_or(""));
    outln!();
    let v = &sc["normalized_result"];
    let shown = if full { v.clone() } else { reva_mcp::contract::summarize(v, 50, 400, 0).0 };
    print_json(&shown)
}

/// JSON en línea o `@fichero`.
pub fn json_arg(s: Option<&str>) -> R<Value> {
    match s {
        None => Ok(Value::Null),
        Some(x) if x.starts_with('@') => {
            let t = std::fs::read_to_string(&x[1..]).map_err(|e| format!("{}: {e}", &x[1..]))?;
            serde_json::from_str(&t).map_err(|e| format!("{}: {e}", &x[1..]))
        }
        Some(x) => serde_json::from_str(x).map_err(|e| format!("JSON inválido: {e}")),
    }
}

pub fn abs(p: &Path) -> String {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().into_owned()
}

/// `reva run`: captura y, con --save, guarda la captura en JSON.
pub fn run(args: Value, save: Option<&Path>, json_out: bool, full: bool) -> R<()> {
    let mut srv = server();
    let mut a = args;
    a["detail"] = json!("complete");
    let r = srv.call("reva_capture_process", &a);
    if r["isError"] == json!(true) {
        return Err(r["structuredContent"]["error"]["message"].as_str().unwrap_or("error").to_string());
    }
    if let Some(p) = save {
        let v = &r["structuredContent"]["normalized_result"];
        std::fs::write(p, serde_json::to_string_pretty(v).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", p.display()))?;
        errln!("captura guardada en {}", p.display());
    }
    if json_out {
        return print_json(&r["structuredContent"]);
    }
    let v = &r["structuredContent"]["normalized_result"];
    outln!("{}", r["content"][0]["text"].as_str().unwrap_or("").lines().next().unwrap_or(""));
    outln!();
    let out = v["output"].as_str().unwrap_or("");
    let lines: Vec<&str> = out.lines().collect();
    let tail = if full { &lines[..] } else { &lines[lines.len().saturating_sub(40)..] };
    outln!("── salida ({} líneas{}) ──", lines.len(), if !full && lines.len() > 40 { ", últimas 40" } else { "" });
    for l in tail {
        outln!("{l}");
    }
    outln!("── ficheros ──");
    for k in ["created", "modified", "deleted"] {
        for f in v["filesystem"][k].as_array().into_iter().flatten().take(if full { usize::MAX } else { 30 }) {
            outln!("  {k:9} {}", f["path"].as_str().unwrap_or(""));
        }
    }
    if let Some(sc) = v["syscalls"].as_object() {
        outln!("── syscalls ──");
        for f in sc.get("network").and_then(Value::as_array).into_iter().flatten().take(30) {
            outln!("  red   {}", f["endpoint"].as_str().unwrap_or(""));
        }
        for f in sc.get("exec").and_then(Value::as_array).into_iter().flatten().take(30) {
            outln!("  exec  {}", f["path"].as_str().unwrap_or(""));
        }
    }
    for e in v["events"].as_array().into_iter().flatten() {
        if e["kind"] == "expect_timeout" || e["kind"] == "expect_failed" {
            outln!("  ! paso {}: {} ({})", e["step"], e["kind"].as_str().unwrap_or(""), e["pattern"].as_str().unwrap_or(""));
        }
    }
    Ok(())
}

/// `reva compare-runs a.json b.json`
pub fn compare_runs(a: &Path, b: &Path, ignore: &[String], json_out: bool, full: bool) -> R<()> {
    tool("reva_compare_process_runs", json!({ "a": abs(a), "b": abs(b), "ignore": ignore }), json_out, full)
}

/// `reva tweak`: abre el binario y genera el proyecto Theos.
pub fn tweak(file: &Path, arch: Option<&str>, mut args: Value, json_out: bool, full: bool) -> R<()> {
    let mut srv = server();
    let id = srv.open(file, arch, Some("native"))?;
    args["session_id"] = json!(id);
    tool_with(&mut srv, "reva_generate_theos_tweak", &mut args, json_out, full)
}

/// `reva doctor`: tabla legible (o JSON con --json).
pub fn doctor(deep: bool, json_out: bool) -> R<()> {
    let v = reva_backends::doctor::doctor(deep, reva_live::status());
    if json_out {
        return print_json(&v);
    }
    outln!("Reva {} — {} ({}/{})", v["reva"]["version"].as_str().unwrap_or(""), v["status"].as_str().unwrap_or(""), v["reva"]["os"].as_str().unwrap_or(""), v["reva"]["arch"].as_str().unwrap_or(""));
    outln!("motor nativo: ok · carpeta: {}{}", v["reva"]["home"].as_str().unwrap_or(""), if v["reva"]["home_writable"] == json!(true) { "" } else { " (¡sin permiso de escritura!)" });
    outln!();
    let en = reva_core::i18n::is_en();
    let tr = |x: &str| if en { reva_core::i18n::messages().localize(x) } else { x.to_string() };
    for t in v["tools"].as_array().into_iter().flatten() {
        let st = t["status"].as_str().unwrap_or("");
        let mark = match st {
            "ok" => "✓",
            "broken" => "✗",
            "missing" => "·",
            _ => "·",
        };
        let detail = match st {
            "ok" => format!("{}{}", t["path"].as_str().unwrap_or(""), t["version"].as_str().map(|v| format!(" ({v})")).unwrap_or_default()),
            "broken" => t["problems"].as_array().map(|p| p.iter().filter_map(Value::as_str).map(&tr).collect::<Vec<_>>().join("; ")).unwrap_or_default(),
            _ => format!("{} — {}", if en { "not installed" } else { "no instalado" }, tr(t["remediation"]["hint"].as_str().unwrap_or(""))),
        };
        let line = format!("{mark} {:<10} {:<9} {detail}", t["id"].as_str().unwrap_or(""), t["category"].as_str().unwrap_or(""));
        let mut o = std::io::stdout().lock();
        use std::io::Write as _;
        let _ = writeln!(o, "{line}");
    }
    outln!();
    let live = &v["live"];
    outln!("en vivo: PTY ✓ · syscalls {} · navegador {} · adb {} · Frida {}",
        if live["process_capture"]["syscalls"] == json!(true) { "✓" } else { "·" },
        if live["browser"]["available"] == json!(true) { "✓" } else { "·" },
        if live["adb"]["available"] == json!(true) { "✓" } else { "·" },
        if live["frida"]["available"] == json!(true) { "✓" } else { "·" });
    for b in v["mcp_bridges"].as_array().into_iter().flatten() {
        outln!("puente MCP {}: {} ({})", b["bridge"].as_str().unwrap_or(""), b["status"].as_str().unwrap_or(""), b["url"].as_str().unwrap_or(""));
    }
    let agents: Vec<String> = v["agents"].as_array().into_iter().flatten().filter(|a| a["reva_configured"] == json!(true)).filter_map(|a| a["agent"].as_str().map(str::to_string)).collect();
    outln!("agentes con Reva: {}", if agents.is_empty() { "ninguno (ejecuta `reva setup`)".to_string() } else { agents.join(", ") });
    Ok(())
}
