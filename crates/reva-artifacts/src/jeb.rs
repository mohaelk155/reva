//! Proyectos de JEB (.jdb2): identificación y artefactos referenciados. El
//! contenido completo solo lo abre JEB: Reva lo entrega al puente MCP de JEB
//! (REVA_JEB_MCP_URL) cuando está configurado.

use crate::util::{ascii_strings, sha256};
use crate::{Input, Report};
use serde_json::json;

pub fn sniff(i: &Input) -> bool {
    i.ext() == "jdb2" || i.bytes.starts_with(b"JDB2")
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let mut refs: Vec<String> = ascii_strings(b, 6, 200_000)
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| {
            let l = s.to_lowercase();
            [".apk", ".dex", ".so", ".jar", ".exe", ".dll", ".elf", ".xapk", ".aab"].iter().any(|e| l.ends_with(e))
        })
        .collect();
    refs.sort();
    refs.dedup();
    let bridge = std::env::var("REVA_JEB_MCP_URL").ok();
    let mut rep = Report::new(
        "jeb_project",
        format!("proyecto JEB (.jdb2), {} bytes, {} artefactos referenciados", b.len(), refs.len()),
        json!({ "size": b.len(), "sha256": sha256(b), "magic": String::from_utf8_lossy(&b[..b.len().min(4)]), "referenced_artifacts": refs.iter().take(500).collect::<Vec<_>>(),
                "jeb_bridge": bridge.as_ref().map(|u| json!({ "url": u, "how": "reva_bridge_call bridge=jeb (abre el proyecto en JEB y usa sus herramientas)" })) }),
    );
    rep = rep.limit("proprietary_format", "el formato .jdb2 es propietario de JEB: el análisis guardado (renombrados, decompilaciones) solo se lee a través de JEB; arranca su servidor MCP y define REVA_JEB_MCP_URL");
    Ok(rep)
}
