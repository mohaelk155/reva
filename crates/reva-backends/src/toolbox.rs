//! Caja de herramientas opcionales: WABT (wasm2wat / wasm-validate),
//! Binwalk y unblob (extracción de firmware), capinfos y pwntools (checksec).
//! Cada una sirve para contrastar el resultado nativo de Reva.

use crate::exec;
use crate::registry;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn tool_exe(id: &str, name: &str) -> Option<PathBuf> {
    if let Some((p, _)) = registry::get(id).and_then(registry::locate) {
        // misma carpeta que el ejecutable principal (p. ej. wasm-validate junto a wasm2wat)
        if p.file_stem().is_some_and(|s| s.to_string_lossy() == name) {
            return Some(p);
        }
        let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        if let Some(d) = p.parent() {
            let c = d.join(format!("{name}{ext}"));
            if c.is_file() {
                return Some(c);
            }
        }
    }
    exec::which(name)
}

fn missing(id: &str, name: &str) -> String {
    let hint = registry::get(id).map_or("", |t| t.hint);
    format!("provider_missing: {name} no está instalado — {hint}")
}

/// WAT de WABT para contrastar con el decodificador propio.
pub fn wasm2wat(file: &Path, max: usize) -> Result<Value, String> {
    let w2w = tool_exe("wabt", "wasm2wat").ok_or_else(|| missing("wabt", "wasm2wat"))?;
    let f = file.to_string_lossy().into_owned();
    let o = exec::run(&w2w, &[f.clone(), "--enable-all".into()], None, &[], Duration::from_secs(120), max)?;
    let validate = tool_exe("wabt", "wasm-validate").and_then(|v| {
        exec::run(&v, &[f, "--enable-all".into()], None, &[], Duration::from_secs(60), 1 << 20).ok()
    });
    Ok(json!({
        "tool": w2w.to_string_lossy(), "ok": o.code == Some(0), "wat": o.stdout, "truncated": o.stdout.len() >= max,
        "errors": o.stderr, "validate": validate.map(|v| json!({ "valid": v.code == Some(0), "messages": v.stderr })),
    }))
}

fn list_files(dir: &Path, max: usize) -> Vec<Value> {
    let mut v = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if v.len() < max {
                v.push(json!({ "path": p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().replace('\\', "/"), "size": e.metadata().map(|m| m.len()).unwrap_or(0) }));
            }
        }
    }
    v
}

/// Extracción de firmware con Binwalk o unblob (`engine`: binwalk|unblob|auto).
pub fn extract_firmware(file: &Path, out: &Path, engine: &str) -> Result<Value, String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let f = file.to_string_lossy().into_owned();
    let o = out.to_string_lossy().into_owned();
    let pick = |id: &str, n: &str| tool_exe(id, n).map(|p| (id.to_string(), p));
    let (id, exe) = match engine {
        "binwalk" => pick("binwalk", "binwalk"),
        "unblob" => pick("unblob", "unblob"),
        _ => pick("unblob", "unblob").or_else(|| pick("binwalk", "binwalk")),
    }
    .ok_or_else(|| missing(if engine == "binwalk" { "binwalk" } else { "unblob" }, engine))?;
    let args: Vec<String> = if id == "unblob" {
        vec!["-e".into(), o.clone(), f]
    } else {
        vec!["-e".into(), "-C".into(), o.clone(), f]
    };
    let r = exec::run(&exe, &args, None, &[], Duration::from_secs(1800), 4 << 20)?;
    let files = list_files(out, 20_000);
    Ok(json!({ "engine": id, "tool": exe.to_string_lossy(), "exit_code": r.code, "output_dir": o, "files": files.len(), "items": files.into_iter().take(2000).collect::<Vec<_>>(), "log": r.stdout.lines().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>() }))
}

/// Apktool: decodifica recursos y smali de un APK a `out`.
pub fn apktool_decode(file: &Path, out: &Path) -> Result<Value, String> {
    let exe = tool_exe("apktool", "apktool").ok_or_else(|| missing("apktool", "apktool"))?;
    let r = exec::run(&exe, &["d".into(), "-f".into(), "-o".into(), out.to_string_lossy().into_owned(), file.to_string_lossy().into_owned()], None, &[], Duration::from_secs(1800), 2 << 20)?;
    let files = list_files(out, 50_000);
    let smali = files.iter().filter(|f| f["path"].as_str().is_some_and(|p| p.ends_with(".smali"))).count();
    let res = files.iter().filter(|f| f["path"].as_str().is_some_and(|p| p.starts_with("res/"))).count();
    Ok(json!({ "tool": exe.to_string_lossy(), "exit_code": r.code, "output_dir": out.to_string_lossy(), "files": files.len(), "smali_files": smali, "resource_files": res,
               "manifest": std::fs::read_to_string(out.join("AndroidManifest.xml")).ok().map(|m| m.chars().take(20_000).collect::<String>()), "log": r.stdout.lines().take(40).collect::<Vec<_>>() }))
}

/// capinfos: metadatos de una captura.
pub fn capinfos(file: &Path) -> Result<Value, String> {
    let exe = tool_exe("tshark", "capinfos").ok_or_else(|| missing("tshark", "capinfos"))?;
    let r = exec::run(&exe, &["-M".into(), file.to_string_lossy().into_owned()], None, &[], Duration::from_secs(120), 1 << 20)?;
    let mut fields = serde_json::Map::new();
    for l in r.stdout.lines() {
        if let Some((k, v)) = l.split_once(':') {
            if !k.trim().is_empty() && !l.starts_with(' ') {
                fields.insert(k.trim().to_string(), json!(v.trim()));
            }
        }
    }
    Ok(json!({ "tool": exe.to_string_lossy(), "fields": fields }))
}

/// checksec de pwntools para contrastar con reva_inspect_binary_hardening.
pub fn checksec(file: &Path) -> Result<Value, String> {
    let f = file.to_string_lossy().into_owned();
    let (exe, args) = if let Some(p) = exec::which("pwn") {
        (p, vec!["checksec".to_string(), "--file".into(), f])
    } else if let Some(p) = exec::which("checksec") {
        (p, vec!["--file".to_string(), f])
    } else {
        return Err(missing("pwntools", "pwn checksec"));
    };
    let r = exec::run(&exe, &args, None, &[("TERM".into(), "dumb".into()), ("PWNLIB_NOTERM".into(), "1".into())], Duration::from_secs(60), 1 << 20)?;
    let text = format!("{}\n{}", r.stdout, r.stderr);
    let mut props = serde_json::Map::new();
    for l in text.lines() {
        let l = l.trim();
        if let Some((k, v)) = l.split_once(':') {
            let k = k.trim();
            if ["Arch", "RELRO", "Stack", "NX", "PIE", "RUNPATH", "RPATH", "SHSTK", "IBT", "Stripped", "FORTIFY", "Debuginfo", "ASAN", "UBSAN"].contains(&k) {
                props.insert(k.to_lowercase(), json!(v.trim()));
            }
        }
    }
    Ok(json!({ "tool": exe.to_string_lossy(), "properties": props, "raw": text.lines().filter(|l| !l.trim().is_empty()).take(40).collect::<Vec<_>>() }))
}
