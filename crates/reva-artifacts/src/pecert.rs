//! Certificados Authenticode de PE: WIN_CERTIFICATE → PKCS#7 SignedData → X.509.

use crate::util::Rd;
use crate::{Input, Report};
use reva_core::evidence::Location;
use serde_json::json;

pub fn sniff(i: &Input) -> bool {
    i.bytes.starts_with(b"MZ") && security_dir(&i.bytes).is_some_and(|(_, s)| s > 0)
}

/// (offset de fichero, tamaño) de IMAGE_DIRECTORY_ENTRY_SECURITY.
pub fn security_dir(b: &[u8]) -> Option<(usize, usize)> {
    let pe = goblin::pe::PE::parse(b).ok()?;
    let d = pe
        .header
        .optional_header?
        .data_directories
        .get_certificate_table()
        .copied()?;
    Some((d.virtual_address as usize, d.size as usize))
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    goblin::pe::PE::parse(b).map_err(|e| format!("PE inválido: {e}"))?;
    let Some((off, size)) = security_dir(b).filter(|x| x.1 > 0) else {
        return Ok(Report::new(
            "pe_certificates",
            "sin firma Authenticode (directorio de seguridad vacío)",
            json!({ "certificates": [], "signed": false }),
        ));
    };
    let table = b
        .get(off..off.saturating_add(size))
        .ok_or("el directorio de seguridad apunta fuera del fichero")?;
    let mut r = Rd::new(table);
    let mut entries = Vec::new();
    let mut rep = Report::new("pe_certificates", "", json!(null));
    while r.left() >= 8 {
        let start = r.pos;
        let (Some(len), Some(rev), Some(ty)) = (r.u32le(), r.u16le(), r.u16le()) else {
            break;
        };
        if len < 8 {
            break;
        }
        let Some(body) = r.bytes(len as usize - 8) else {
            break;
        };
        let _ = r.skip((8 - (len as usize % 8)) % 8);
        let kind = match ty {
            1 => "X509",
            2 => "PKCS_SIGNED_DATA",
            3 => "RESERVED_1",
            4 => "TS_STACK_SIGNED",
            _ => "?",
        };
        let sd = if ty == 2 {
            crate::der::signed_data(body)
        } else {
            None
        };
        rep = rep.loc(
            Location::at_offset((off + start) as u64)
                .fact(format!("WIN_CERTIFICATE {kind} rev {rev:#x}")),
        );
        entries.push(json!({
            "offset": off + start, "length": len, "revision": format!("{rev:#x}"), "type": kind,
            "signed_data": sd,
        }));
        if entries.len() > 64 {
            break;
        }
    }
    let certs: usize = entries
        .iter()
        .map(|e| {
            e["signed_data"]["certificates"]
                .as_array()
                .map_or(0, Vec::len)
        })
        .sum();
    let subject = entries.iter().find_map(|e| {
        e["signed_data"]["certificates"]
            .as_array()
            .and_then(|c| {
                c.iter()
                    .find(|x| x["self_signed"] == json!(false))
                    .or(c.first())
            })
            .and_then(|c| c["subject"].as_str().map(str::to_string))
    });
    rep.summary = format!(
        "{} firmas, {certs} certificados{}",
        entries.len(),
        subject
            .map(|s| format!(" — firmante: {s}"))
            .unwrap_or_default()
    );
    rep.data = json!({ "signed": true, "entries": entries });
    Ok(rep.limit("not_verified", "la firma se decodifica pero no se verifica criptográficamente ni contra la cadena de confianza"))
}
