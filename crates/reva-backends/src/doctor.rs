//! `reva doctor`: preparación de Reva, de los proveedores (Ghidra, IDA,
//! Hopper, JEB…), de las herramientas opcionales, de las capacidades en vivo
//! y de los agentes configurados, con la acción de remedio de cada fallo.

use crate::registry::{self, Tool, TOOLS};
use crate::{exec, mcpclient, providers};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

pub const SMOKE_ELF: &[u8] = include_bytes!("smoke.elf");

/// Versión mayor de Java (`java -version`).
pub fn java_major(exe: &Path) -> Option<u32> {
    let o = exec::run(exe, &["-version".into()], None, &[], Duration::from_secs(20), 64 << 10).ok()?;
    let t = format!("{}{}", o.stdout, o.stderr);
    let l = t.lines().find(|l| l.contains("version \""))?;
    let v = l.split('"').nth(1)?;
    let mut it = v.split('.');
    let a: u32 = it.next()?.parse().ok()?;
    if a == 1 {
        it.next()?.parse().ok()
    } else {
        Some(a)
    }
}

fn ghidra_version(exe: &Path) -> Option<String> {
    let root = exe.parent()?.parent()?;
    let t = std::fs::read_to_string(root.join("Ghidra").join("application.properties")).ok()?;
    t.lines()
        .find_map(|l| l.strip_prefix("application.version="))
        .map(|s| s.trim().to_string())
}

fn check_tool(t: &Tool, deep: bool) -> Value {
    let Some((exe, source)) = registry::locate(t) else {
        let st = if t.category == "provider" && t.id != "objdump" { "missing" } else { "optional_missing" };
        return json!({ "id": t.id, "name": t.name, "category": t.category, "status": st, "remediation": { "action": format!("install_{}", t.id), "hint": t.hint } });
    };
    let mut v = json!({ "id": t.id, "name": t.name, "category": t.category, "status": "ok", "path": exe.to_string_lossy(), "source": source });
    let mut problems: Vec<String> = Vec::new();
    match t.id {
        "ghidra" => {
            v["version"] = json!(ghidra_version(&exe));
            match registry::get("java").and_then(registry::locate) {
                Some((j, _)) => {
                    let m = java_major(&j);
                    v["java"] = json!({ "path": j.to_string_lossy(), "major": m });
                    if m.is_none_or(|m| m < 21) {
                        problems.push(format!("Ghidra 11.2+ necesita Java 21 (encontrado {m:?}) — reva tools install java"));
                    }
                }
                None => problems.push("falta Java 21 — reva tools install java".into()),
            }
            if deep && problems.is_empty() {
                let f = std::env::temp_dir().join("reva-smoke.elf");
                let _ = std::fs::write(&f, SMOKE_ELF);
                let mut r = providers::Request::new("ghidra", &f);
                r.target = Some("*".into());
                r.use_cache = false;
                r.timeout = Duration::from_secs(300);
                match providers::analyze(&r) {
                    Ok(x) => v["smoke_test"] = json!({ "ok": true, "functions": x["function_count"], "decompiled": x["decompiled"].as_array().map_or(0, Vec::len), "seconds": x["seconds"] }),
                    Err(e) => {
                        v["smoke_test"] = json!({ "ok": false, "error": e });
                        problems.push("la prueba headless falló".into());
                    }
                }
            }
        }
        "java" => {
            let m = java_major(&exe);
            v["version"] = json!(m.map(|m| m.to_string()));
            if m.is_none() {
                problems.push("`java -version` no respondió (¿stub sin JDK?)".into());
            }
        }
        "ida" => {
            let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
            v["idapython"] = json!(dir.join("python").is_dir() || dir.join("../Resources/python").is_dir());
            if let Some(n) = dir.file_name() {
                v["version"] = json!(n.to_string_lossy());
            }
        }
        _ => {
            v["version"] = json!(registry::version(t, &exe));
        }
    }
    if !problems.is_empty() {
        v["status"] = json!("broken");
        v["problems"] = json!(problems);
        v["remediation"] = json!({ "action": format!("repair_{}", t.id), "hint": t.hint });
    }
    v
}

fn agent_configs() -> Value {
    let home = std::path::PathBuf::from(std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default());
    let appdata = std::env::var("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(|_| home.join(".config"));
    let cands: Vec<(&str, std::path::PathBuf)> = vec![
        ("claude_code", home.join(".claude.json")),
        ("claude_desktop", if cfg!(target_os = "macos") { home.join("Library/Application Support/Claude/claude_desktop_config.json") } else { appdata.join("Claude").join("claude_desktop_config.json") }),
        ("cursor", home.join(".cursor").join("mcp.json")),
        ("codex", home.join(".codex").join("config.toml")),
        ("gemini", home.join(".gemini").join("settings.json")),
        ("grok", std::env::var("GROK_HOME").map(std::path::PathBuf::from).unwrap_or_else(|_| home.join(".grok")).join("config.toml")),
    ];
    json!(cands
        .into_iter()
        .map(|(n, p)| {
            let t = std::fs::read_to_string(&p).ok();
            json!({ "agent": n, "config": p.to_string_lossy(), "exists": t.is_some(), "reva_configured": t.as_deref().is_some_and(|x| x.contains("reva")) })
        })
        .collect::<Vec<_>>())
}

/// Diagnóstico completo. `deep` ejecuta pruebas reales (p. ej. Ghidra headless).
pub fn doctor(deep: bool, live: Value) -> Value {
    let tools: Vec<Value> = TOOLS.iter().map(|t| check_tool(t, deep)).collect();
    let bridges: Vec<Value> = mcpclient::bridges()
        .into_iter()
        .map(|(n, u)| match mcpclient::Client::connect(&u, std::env::var(format!("REVA_{}_MCP_TOKEN", n.to_uppercase())).ok().as_deref()) {
            Ok(mut c) => {
                let tools = c.tools().ok().and_then(|t| t.as_array().map(Vec::len));
                let info = c.server_info.clone();
                c.close();
                json!({ "bridge": n, "url": u, "status": "ok", "server": info, "tools": tools })
            }
            Err(e) => json!({ "bridge": n, "url": u, "status": "unreachable", "error": e, "remediation": { "action": format!("start_{n}_mcp"), "hint": "arranca el servidor MCP del proveedor y comprueba la URL" } }),
        })
        .collect();
    let home = registry::reva_home();
    let writable = std::fs::create_dir_all(&home).is_ok() && std::fs::write(home.join(".doctor"), b"ok").is_ok();
    let _ = std::fs::remove_file(home.join(".doctor"));
    let count = |s: &str| tools.iter().filter(|t| t["status"] == s).count();
    let providers_ready: Vec<&str> = tools
        .iter()
        .filter(|t| t["category"] == "provider" && t["status"] == "ok")
        .filter_map(|t| t["id"].as_str())
        .collect();
    let overall = if !writable || count("broken") > 0 { "attention" } else { "ready" };
    json!({
        "status": overall,
        "reva": { "version": env!("CARGO_PKG_VERSION"), "home": home.to_string_lossy(), "home_writable": writable, "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
                  "native_engine": "ok (Mach-O/ELF/PE, desensamblador, decompilador, emulador ARM64 propios: no necesita proveedores externos)" },
        "summary": { "ok": count("ok"), "broken": count("broken"), "missing_providers": count("missing"), "optional_missing": count("optional_missing"), "providers_ready": providers_ready },
        "tools": tools,
        "mcp_bridges": bridges,
        "live": live,
        "agents": agent_configs(),
        "deep": deep,
    })
}
