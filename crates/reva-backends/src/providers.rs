//! Ejecución headless de Ghidra, IDA y Hopper con scripts de exportación
//! propios. El resultado se normaliza al mismo esquema y se cachea por
//! SHA-256 del fichero en ~/.reva/cache.

use crate::exec;
use crate::registry::{self, reva_home};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const GHIDRA_SCRIPT: &str = include_str!("RevaExport.java");
pub const IDA_SCRIPT: &str = include_str!("reva_ida_export.py");
pub const HOPPER_SCRIPT: &str = include_str!("reva_hopper_export.py");

#[derive(Debug, Clone)]
pub struct Request {
    pub provider: String,
    pub file: PathBuf,
    /// Función a descompilar: nombre, 0xdirección, "*" (las primeras) o None.
    pub target: Option<String>,
    pub max_decompile: usize,
    pub max_functions: usize,
    pub max_strings: usize,
    pub timeout: Duration,
    pub use_cache: bool,
    /// Procesador forzado para Ghidra (p. ej. "x86:LE:16:Real Mode").
    pub processor: Option<String>,
}

impl Request {
    pub fn new(provider: &str, file: &Path) -> Self {
        Request {
            provider: provider.to_string(),
            file: file.to_path_buf(),
            target: None,
            max_decompile: 1,
            max_functions: 20_000,
            max_strings: 5_000,
            timeout: Duration::from_secs(1800),
            use_cache: true,
            processor: None,
        }
    }
}

fn file_sha(p: &Path) -> Result<String, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect())
}

fn cache_path(r: &Request, sha: &str) -> PathBuf {
    let t: String = r
        .target
        .clone()
        .unwrap_or_else(|| "-".into())
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(60)
        .collect();
    reva_home().join("cache").join(&r.provider).join(format!(
        "{sha}-{t}-{}-{}-{}.json",
        r.max_decompile, r.max_functions, r.max_strings
    ))
}

fn java_env() -> Vec<(String, String)> {
    let mut env = Vec::new();
    if let Some((java, _)) = registry::get("java").and_then(registry::locate) {
        if let Some(home) = java.parent().and_then(Path::parent) {
            env.push(("JAVA_HOME".into(), home.to_string_lossy().into_owned()));
            let sep = if cfg!(windows) { ";" } else { ":" };
            let path = std::env::var("PATH").unwrap_or_default();
            env.push((
                "PATH".into(),
                format!("{}{sep}{path}", home.join("bin").to_string_lossy()),
            ));
        }
    }
    env
}

fn missing(id: &str) -> String {
    let hint = registry::get(id).map_or("", |t| t.hint);
    format!("provider_missing: {id} no está instalado o no se encuentra — {hint}")
}

/// Ejecuta el análisis con el proveedor indicado.
pub fn analyze(r: &Request) -> Result<Value, String> {
    let tool = registry::get(&r.provider).ok_or_else(|| format!("invalid_request: proveedor desconocido: {}", r.provider))?;
    let sha = file_sha(&r.file)?;
    let cp = cache_path(r, &sha);
    if r.use_cache {
        if let Some(v) = std::fs::read_to_string(&cp).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
            let mut v = v;
            v["cached"] = json!(true);
            return Ok(v);
        }
    }
    let (exe, _) = registry::locate(tool).ok_or_else(|| missing(tool.id))?;
    let work = exec::temp_dir(&r.provider)?;
    let out = work.join("export.json");
    let target = r.target.clone().unwrap_or_else(|| "-".into());
    let file = r.file.canonicalize().unwrap_or_else(|_| r.file.clone());
    let (args, env): (Vec<String>, Vec<(String, String)>) = match tool.id {
        "ghidra" => {
            std::fs::write(work.join("RevaExport.java"), GHIDRA_SCRIPT).map_err(|e| e.to_string())?;
            let mut a = vec![
                work.to_string_lossy().into_owned(),
                "reva".into(),
                "-import".into(),
                file.to_string_lossy().into_owned(),
                "-scriptPath".into(),
                work.to_string_lossy().into_owned(),
                "-postScript".into(),
                "RevaExport.java".into(),
                out.to_string_lossy().into_owned(),
                target.clone(),
                r.max_decompile.to_string(),
                r.max_functions.to_string(),
                r.max_strings.to_string(),
                "-deleteProject".into(),
                "-analysisTimeoutPerFile".into(),
                r.timeout.as_secs().to_string(),
            ];
            if let Some(p) = &r.processor {
                a.push("-processor".into());
                a.push(p.clone());
            }
            (a, java_env())
        }
        "ida" => {
            let script = work.join("reva_ida_export.py");
            std::fs::write(&script, IDA_SCRIPT).map_err(|e| e.to_string())?;
            let cfg = json!({ "out": out.to_string_lossy(), "target": target, "max_decomp": r.max_decompile, "max_funcs": r.max_functions, "max_strings": r.max_strings });
            let db = work.join("db");
            (
                vec![
                    "-A".into(),
                    format!("-L{}", work.join("ida.log").to_string_lossy()),
                    format!("-S{}", script.to_string_lossy()),
                    format!("-o{}", db.to_string_lossy()),
                    file.to_string_lossy().into_owned(),
                ],
                vec![("REVA_EXPORT_ARGS".into(), cfg.to_string())],
            )
        }
        "hopper" => {
            let script = work.join("reva_hopper_export.py");
            std::fs::write(&script, HOPPER_SCRIPT).map_err(|e| e.to_string())?;
            let cfg = json!({ "out": out.to_string_lossy(), "target": target, "max_decomp": r.max_decompile, "max_funcs": r.max_functions, "max_strings": r.max_strings });
            (
                vec!["-e".into(), file.to_string_lossy().into_owned(), "-Y".into(), script.to_string_lossy().into_owned()],
                vec![("REVA_HOPPER_ARGS".into(), cfg.to_string())],
            )
        }
        other => {
            return Err(format!(
                "capability_unavailable: {other} no tiene modo headless con exportación; usa reva providers --provider {other} o su puente MCP"
            ))
        }
    };
    let o = exec::run(&exe, &args, Some(&work), &env, r.timeout + Duration::from_secs(120), 8 << 20)?;
    let text = std::fs::read_to_string(&out);
    let res = match text {
        Ok(t) => {
            let mut v: Value = serde_json::from_str(&t).map_err(|e| format!("exportación de {} inválida: {e}", tool.name))?;
            v["provider"] = json!(tool.id);
            v["executable"] = json!(exe.to_string_lossy());
            v["file_sha256"] = json!(sha);
            v["seconds"] = json!(o.seconds);
            v["cached"] = json!(false);
            if let Some(dir) = cp.parent() {
                let _ = std::fs::create_dir_all(dir);
                let _ = std::fs::write(&cp, v.to_string());
            }
            Ok(v)
        }
        Err(_) => {
            let log = std::fs::read_to_string(work.join("ida.log")).unwrap_or_default();
            let tail: Vec<&str> = o
                .stdout
                .lines()
                .chain(o.stderr.lines())
                .chain(log.lines())
                .filter(|l| !l.trim().is_empty())
                .collect();
            let tail = tail.get(tail.len().saturating_sub(12)..).unwrap_or(&[]).join("\n");
            Err(if o.timed_out {
                format!("resource_constraint: {} superó {}s", tool.name, r.timeout.as_secs())
            } else {
                format!("{} no produjo la exportación (código {:?}):\n{tail}", tool.name, o.code)
            })
        }
    };
    let _ = std::fs::remove_dir_all(&work);
    res
}

/// Vista resumida (para respuestas MCP): recorta listas largas.
pub fn summarize(v: &Value, max_items: usize) -> Value {
    let mut s = v.clone();
    for k in ["functions", "strings", "imports", "exports", "memory"] {
        if let Some(a) = s[k].as_array() {
            let n = a.len();
            if n > max_items {
                s[k] = json!(a.iter().take(max_items).cloned().collect::<Vec<_>>());
                s[format!("{k}_truncated")] = json!(n);
            }
        }
    }
    s
}
