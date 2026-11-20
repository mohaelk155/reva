//! Binarios `deno compile`: trailer d3n0l4nd (formato antiguo) o sección
//! `d3n0l4nd` / recurso (formato ≥ 1.46 vía sui), metadatos y módulos embebidos.

use crate::util::{find, find_all, rfind};
use crate::{Input, Report};
use reva_core::evidence::Location;
use serde_json::{json, Value};

const MAGIC: &[u8] = b"d3n0l4nd";

pub fn sniff(i: &Input) -> bool {
    crate::is_native(&i.bytes) && find(&i.bytes, MAGIC).is_some()
}

fn balanced(b: &[u8], st: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (k, &c) in b.iter().enumerate().skip(st).take(1 << 20) {
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
            continue;
        }
        match c {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

fn metadata_json(b: &[u8]) -> Option<(usize, Value)> {
    // Objeto JSON que contenga las claves típicas de los metadatos de Deno.
    for key in [&b"\"entrypoint_key\""[..], b"\"entrypoint\""] {
        for p in find_all(b, key, 16) {
            let lo = p.saturating_sub(64 << 10);
            let mut tries = 0;
            for st in (lo..p).rev().filter(|&k| b.get(k) == Some(&b'{')) {
                tries += 1;
                if tries > 64 {
                    break;
                }
                let Some(end) = balanced(b, st) else { continue };
                if end < p {
                    continue;
                }
                if let Ok(v) = serde_json::from_slice::<Value>(&b[st..=end]) {
                    if v.get("entrypoint_key").is_some() || v.get("entrypoint").is_some() {
                        return Some((st, v));
                    }
                }
            }
        }
    }
    None
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let mut rep = Report::new("deno", "", Value::Null);
    let positions = find_all(b, MAGIC, 64);
    if positions.is_empty() {
        return Err("no se encontró la marca d3n0l4nd".into());
    }
    let section = crate::util::sections(b)
        .into_iter()
        .find(|(n, _, _)| n.contains("d3n0l4nd"));
    let layout = if section.is_some() {
        "section"
    } else if rfind(b, MAGIC).is_some_and(|p| p + 40 >= b.len()) {
        "trailer"
    } else {
        "embedded"
    };
    let meta = metadata_json(b);
    let mut modules: Vec<String> = Vec::new();
    for pat in [
        &b"file:///"[..],
        b"https://deno.land/",
        b"https://jsr.io/",
        b"npm:/",
    ] {
        for p in find_all(b, pat, 5000) {
            let end = b[p..]
                .iter()
                .take(512)
                .position(|&c| c == 0 || c == b'"' || c < 0x20)
                .unwrap_or(0);
            if end > pat.len() {
                let s = String::from_utf8_lossy(&b[p..p + end]).into_owned();
                if !modules.contains(&s) {
                    modules.push(s);
                }
            }
        }
    }
    modules.sort();
    let deno_ver = find(b, b"Deno/")
        .and_then(|p| crate::util::cstr_at(b, p + 5, 32))
        .map(|v| {
            v.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
                .next()
                .unwrap_or("")
                .to_string()
        });
    if let Some((off, _)) = &meta {
        rep = rep.loc(Location::at_offset(*off as u64).fact("metadatos de deno compile (JSON)"));
    } else {
        rep = rep.limit("metadata_not_found", "no se localizó el JSON de metadatos (formato eszip binario nuevo); se listan especificadores de módulo encontrados como cadenas");
    }
    for p in &positions {
        rep = rep.loc(Location::at_offset(*p as u64).fact("marca d3n0l4nd"));
    }
    let entry = meta.as_ref().and_then(|(_, m)| {
        m["entrypoint_key"]
            .as_str()
            .or(m["entrypoint"].as_str())
            .map(str::to_string)
    });
    rep.summary = format!(
        "binario deno compile ({layout}), entrada {}, {} módulos referenciados",
        entry.clone().unwrap_or_else(|| "?".into()),
        modules.len()
    );
    rep.data = json!({
        "layout": layout, "magic_offsets": positions, "section": section.map(|(n, o, s)| json!({ "name": n, "offset": o, "size": s })),
        "metadata": meta.map(|(_, m)| m), "entrypoint": entry, "modules": modules, "deno_version": deno_ver,
    });
    Ok(rep.limit(
        "eszip_not_decoded",
        "el contenido de los módulos (eszip) no se extrae; se listan especificadores",
    ))
}
