//! Paquetes Godot (.pck, también embebidos al final del ejecutable):
//! versión del motor, formato, cifrado y lista de ficheros.

use crate::util::{hex, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

const MAGIC: &[u8] = b"GDPC";

/// Inicio del PCK: al principio, o embebido (… pck | u64 tamaño | "GDPC").
fn pck_start(b: &[u8]) -> Option<usize> {
    if b.starts_with(MAGIC) {
        return Some(0);
    }
    if b.ends_with(MAGIC) && b.len() > 12 {
        let n = b.len();
        let sz = u64::from_le_bytes(b.get(n - 12..n - 4)?.try_into().ok()?) as usize;
        let start = (n - 12).checked_sub(sz)?;
        if b.get(start..start + 4) == Some(MAGIC) {
            return Some(start);
        }
    }
    // Sección "pck" en ejecutables de Godot 4.
    crate::util::sections(b)
        .into_iter()
        .find(|(n, _, _)| n == "pck" || n.ends_with(",pck"))
        .map(|(_, o, _)| o)
        .filter(|&o| b.get(o..o + 4) == Some(MAGIC))
}

pub fn sniff(i: &Input) -> bool {
    pck_start(&i.bytes).is_some()
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let base = pck_start(b).ok_or("no se encontró un PCK de Godot")?;
    let mut r = Rd::at(b, base + 4);
    let fmt = r.u32le().ok_or("cabecera truncada")?;
    let (maj, min, pat) = (
        r.u32le().unwrap_or(0),
        r.u32le().unwrap_or(0),
        r.u32le().unwrap_or(0),
    );
    let mut rep = Report::new("godot_pck", "", Value::Null);
    let mut flags = 0u32;
    let mut file_base = 0u64;
    let mut dir_off = None;
    if fmt >= 2 {
        flags = r.u32le().unwrap_or(0);
        file_base = r.u64le().unwrap_or(0);
    }
    if fmt >= 3 {
        dir_off = r.u64le();
    }
    r.skip(16 * 4).ok_or("cabecera truncada")?;
    if let Some(d) = dir_off {
        r.pos = base + d as usize;
    }
    let enc_dir = flags & 1 != 0;
    let rel_base = flags & 2 != 0;
    let mut files = Vec::new();
    let mut by_ext: std::collections::BTreeMap<String, u64> = Default::default();
    if enc_dir {
        rep = rep.limit("encrypted_directory", "el directorio del PCK está cifrado (AES-256 con la clave de exportación): no se pueden listar los ficheros");
    } else {
        let n = r.u32le().ok_or("directorio truncado")?;
        for _ in 0..n.min(500_000) {
            let Some(pl) = r.u32le() else { break };
            let Some(p) = r.bytes(pl as usize) else { break };
            let path = String::from_utf8_lossy(p)
                .trim_end_matches('\0')
                .to_string();
            let (Some(off), Some(size), Some(md5)) = (r.u64le(), r.u64le(), r.bytes(16)) else {
                break;
            };
            let fflags = if fmt >= 2 { r.u32le().unwrap_or(0) } else { 0 };
            let abs = if rel_base || fmt >= 3 {
                base as u64 + file_base + off
            } else {
                base as u64 + off
            };
            let ext = path
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default();
            *by_ext.entry(ext).or_default() += 1;
            files.push(json!({ "path": path, "offset": abs, "size": size, "md5": hex(md5), "encrypted": fflags & 1 != 0, "removal": fflags & 2 != 0 }));
        }
    }
    let scripts: Vec<&str> = files
        .iter()
        .filter_map(|f| f["path"].as_str())
        .filter(|p| {
            p.ends_with(".gd") || p.ends_with(".gdc") || p.ends_with(".gde") || p.ends_with(".cs")
        })
        .collect();
    if files
        .iter()
        .any(|f| f["path"].as_str().is_some_and(|p| p.ends_with(".gde")))
        || files.iter().any(|f| f["encrypted"] == json!(true))
    {
        rep = rep.limit(
            "encrypted_files",
            "hay ficheros cifrados (.gde o flag de cifrado)",
        );
    }
    rep = rep.loc(
        Location::at_offset(base as u64)
            .fact(format!("PCK formato {fmt}, Godot {maj}.{min}.{pat}")),
    );
    rep.summary = format!(
        "PCK Godot {maj}.{min}.{pat} (formato {fmt}){}: {} ficheros, {} scripts",
        if base > 0 { " embebido" } else { "" },
        files.len(),
        scripts.len()
    );
    rep.data = json!({
        "offset": base, "embedded": base > 0, "pack_format": fmt, "engine_version": format!("{maj}.{min}.{pat}"),
        "flags": { "encrypted_directory": enc_dir, "relative_file_base": rel_base, "raw": flags }, "file_base": file_base,
        "file_count": files.len(), "by_extension": by_ext, "scripts": scripts, "files": files,
    });
    rep.coverage = Coverage::complete(rep.data["file_count"].as_u64().unwrap_or(0));
    Ok(rep)
}

/// Extrae los ficheros no cifrados del PCK a `dest` (rutas saneadas).
pub fn extract(i: &Input, dest: &std::path::Path) -> Result<Value, String> {
    let rep = inspect(i)?;
    let mut written = Vec::new();
    let mut skipped = Vec::new();
    let mut total = 0u64;
    for f in rep.data["files"].as_array().into_iter().flatten() {
        let path = f["path"].as_str().unwrap_or("");
        let rel = path.trim_start_matches("res://").trim_start_matches("user://").trim_start_matches('/');
        let safe = !rel.is_empty()
            && std::path::Path::new(rel)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !safe {
            skipped.push(json!({ "path": path, "reason": "ruta insegura" }));
            continue;
        }
        if f["encrypted"] == json!(true) {
            skipped.push(json!({ "path": path, "reason": "cifrado" }));
            continue;
        }
        let off = f["offset"].as_u64().unwrap_or(0) as usize;
        let size = f["size"].as_u64().unwrap_or(0) as usize;
        let Some(data) = i.bytes.get(off..off.saturating_add(size)) else {
            skipped.push(json!({ "path": path, "reason": "fuera del fichero" }));
            continue;
        };
        let md5_ok = f["md5"].as_str().map(|m| m == "00000000000000000000000000000000" || crate::util::md5(data) == m);
        let out = dest.join(rel);
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&out, data).map_err(|e| format!("{}: {e}", out.display()))?;
        total += size as u64;
        written.push(json!({ "path": rel, "size": size, "md5_ok": md5_ok }));
    }
    Ok(json!({ "output_dir": dest.to_string_lossy(), "extracted": written.len(), "bytes": total, "files": written, "skipped": skipped, "engine_version": rep.data["engine_version"] }))
}
