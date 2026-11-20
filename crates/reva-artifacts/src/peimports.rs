//! Imports PE: DLLs, nombres u ordinales, RVA de la IAT e imphash (como pefile).

use crate::util::md5;
use crate::{Input, Report};
use goblin::pe::PE;
use reva_core::evidence::{Coverage, Location};
use serde_json::json;

pub fn sniff(i: &Input) -> bool {
    i.bytes.starts_with(b"MZ")
}

/// Nombres conocidos de ordinales (subconjunto de pefile.ordlookup).
fn ord_name(dll: &str, ord: u16) -> Option<&'static str> {
    match (dll, ord) {
        ("ws2_32" | "wsock32", 1) => Some("accept"),
        ("ws2_32" | "wsock32", 2) => Some("bind"),
        ("ws2_32" | "wsock32", 3) => Some("closesocket"),
        ("ws2_32" | "wsock32", 4) => Some("connect"),
        ("ws2_32" | "wsock32", 9) => Some("htons"),
        ("ws2_32" | "wsock32", 11) => Some("inet_addr"),
        ("ws2_32" | "wsock32", 13) => Some("listen"),
        ("ws2_32" | "wsock32", 16) => Some("recv"),
        ("ws2_32" | "wsock32", 19) => Some("send"),
        ("ws2_32" | "wsock32", 23) => Some("socket"),
        ("ws2_32" | "wsock32", 52) => Some("gethostbyname"),
        ("ws2_32" | "wsock32", 115) => Some("wsastartup"),
        ("ws2_32" | "wsock32", 116) => Some("wsacleanup"),
        ("oleaut32", 2) => Some("sysallocstring"),
        ("oleaut32", 6) => Some("sysfreestring"),
        ("oleaut32", 7) => Some("sysstringlen"),
        ("oleaut32", 8) => Some("variantinit"),
        ("oleaut32", 9) => Some("variantclear"),
        _ => None,
    }
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let pe = PE::parse(&i.bytes).map_err(|e| format!("PE inválido: {e}"))?;
    let base = pe.image_base;
    let mut by_dll: Vec<(String, Vec<serde_json::Value>)> = Vec::new();
    let mut imp_parts: Vec<String> = Vec::new();
    let mut r = Report::new("pe_imports", "", json!(null));
    for imp in &pe.imports {
        let dll = imp.dll.to_string();
        let lib = dll.to_ascii_lowercase();
        let stem = lib
            .rsplit_once('.')
            .map_or(lib.as_str(), |(s, e)| {
                if matches!(e, "dll" | "ocx" | "sys") {
                    s
                } else {
                    lib.as_str()
                }
            })
            .to_string();
        let by_ord = imp.ordinal != 0 && (imp.name.starts_with("ORDINAL") || imp.name.is_empty());
        let func = if by_ord {
            ord_name(&stem, imp.ordinal)
                .map(str::to_string)
                .unwrap_or_else(|| format!("ord{}", imp.ordinal))
        } else {
            imp.name.to_string()
        };
        imp_parts.push(format!("{stem}.{}", func.to_ascii_lowercase()));
        let iat_rva = imp.offset;
        let entry = json!({
            "name": if by_ord { None } else { Some(imp.name.to_string()) },
            "ordinal": if by_ord { Some(imp.ordinal) } else { None },
            "iat_rva": format!("{iat_rva:#x}"),
            "iat_va": format!("{:#x}", base + iat_rva as u64),
        });
        r = r.loc(Location::addr(base + iat_rva as u64).fact(format!("{dll}!{func}")));
        match by_dll.iter_mut().find(|(d, _)| *d == dll) {
            Some((_, v)) => v.push(entry),
            None => by_dll.push((dll, vec![entry])),
        }
    }
    let imphash = if imp_parts.is_empty() {
        None
    } else {
        Some(md5(imp_parts.join(",").as_bytes()))
    };
    let dlls: Vec<serde_json::Value> = by_dll
        .iter()
        .map(|(d, f)| json!({ "dll": d, "count": f.len(), "functions": f }))
        .collect();
    let delay = pe
        .header
        .optional_header
        .and_then(|o| o.data_directories.get_delay_import_descriptor().copied())
        .is_some_and(|d| d.size > 0);
    if delay {
        r = r.limit("delay_imports", "hay imports diferidos (delay-load): no se incluyen en la lista ni en el imphash (igual que pefile)");
    }
    r.summary = format!(
        "{} DLLs, {} imports, imphash {}",
        dlls.len(),
        imp_parts.len(),
        imphash.clone().unwrap_or_else(|| "—".into())
    );
    r.data = json!({ "dlls": dlls, "import_count": imp_parts.len(), "imphash": imphash, "image_base": format!("{:#x}", base) });
    r.coverage = Coverage::complete(imp_parts.len() as u64);
    Ok(r)
}
