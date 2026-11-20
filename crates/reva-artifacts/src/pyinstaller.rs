//! Ejecutables PyInstaller: cookie MEI, versión de Python, tabla de contenidos
//! del CArchive, scripts de entrada y PYZ.

use crate::util::{rfind, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

const MAGIC: &[u8] = b"MEI\x0c\x0b\x0a\x0b\x0e";

pub fn sniff(i: &Input) -> bool {
    let b = &i.bytes;
    let tail = b.len().saturating_sub(4 << 20);
    rfind(b.get(tail..).unwrap_or(&[]), MAGIC).is_some()
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let tail = b.len().saturating_sub(4 << 20);
    let cookie =
        tail + rfind(b.get(tail..).unwrap_or(&[]), MAGIC).ok_or("sin cookie MEI de PyInstaller")?;
    let mut r = Rd::at(b, cookie + 8);
    let pkg_len = r.u32be().ok_or("cookie truncada")? as usize;
    let toc_off = r.u32be().ok_or("cookie truncada")? as usize;
    let toc_len = r.u32be().ok_or("cookie truncada")? as usize;
    let pyver = r.u32be().ok_or("cookie truncada")?;
    // PyInstaller ≥ 2.1 añade 64 bytes con el nombre de la libpython.
    let pylib = crate::util::cstr_at(b, cookie + 24, 64);
    let cookie_len = if pylib.as_deref().is_some_and(|s| s.contains("python")) {
        88
    } else {
        24
    };
    let end = cookie + cookie_len;
    let start = end
        .checked_sub(pkg_len)
        .ok_or("tamaño de paquete inválido")?;
    let (maj, min) = if pyver >= 100 {
        (pyver / 100, pyver % 100)
    } else {
        (pyver / 10, pyver % 10)
    };
    let mut rep = Report::new("pyinstaller", "", Value::Null);
    let toc = b
        .get(start + toc_off..start + toc_off + toc_len)
        .ok_or("TOC fuera de rango")?;
    let mut t = Rd::new(toc);
    let mut entries = Vec::new();
    let mut scripts = Vec::new();
    let mut pyz = Vec::new();
    while t.left() >= 18 {
        let e0 = t.pos;
        let Some(elen) = t.u32be() else { break };
        if elen < 18 {
            break;
        }
        let (Some(off), Some(clen), Some(ulen), Some(flag), Some(ty)) =
            (t.u32be(), t.u32be(), t.u32be(), t.u8(), t.u8())
        else {
            break;
        };
        let name = crate::util::cstr_at(toc, t.pos, elen as usize - 18).unwrap_or_default();
        t.pos = e0 + elen as usize;
        let kind = match ty {
            b's' => "script",
            b'z' | b'Z' => "pyz",
            b'm' => "module",
            b'M' => "package",
            b'b' => "binary",
            b'x' => "data",
            b'o' => "runtime_option",
            b'l' => "splash",
            b'd' => "dependency",
            b'n' => "symlink",
            _ => "other",
        };
        let abs = start + off as usize;
        if ty == b's' {
            scripts.push(name.clone());
            rep = rep.loc(
                Location::at_offset(abs as u64)
                    .path(name.clone())
                    .fact("script de entrada (bytecode marshal sin cabecera .pyc)"),
            );
        }
        if ty == b'z' || ty == b'Z' {
            let hdr = b.get(abs..abs + 4);
            pyz.push(json!({ "name": name, "offset": abs, "magic_ok": hdr == Some(b"PYZ\0") }));
        }
        entries.push(json!({ "name": name, "type": kind, "offset": abs, "compressed_size": clen, "size": ulen, "compressed": flag == 1 }));
        if entries.len() >= 100_000 {
            rep = rep.limit("truncated", "TOC con más de 100000 entradas");
            break;
        }
    }
    let options: Vec<&str> = entries
        .iter()
        .filter(|e| e["type"] == "runtime_option")
        .filter_map(|e| e["name"].as_str())
        .collect();
    let encrypted = entries.iter().any(|e| {
        e["name"]
            .as_str()
            .is_some_and(|n| n.contains("pyimod00_crypto_key") || n.contains("tinyaes"))
    });
    if encrypted {
        rep = rep.limit(
            "encrypted_pyz",
            "el PYZ usa cifrado (--key): los módulos no se pueden leer sin la clave",
        );
    }
    rep = rep.loc(Location::at_offset(cookie as u64).fact("cookie MEI"));
    rep.summary = format!(
        "PyInstaller, Python {maj}.{min}: {} entradas, scripts: {}",
        entries.len(),
        if scripts.is_empty() {
            "—".into()
        } else {
            scripts.join(", ")
        }
    );
    rep.data = json!({
        "cookie_offset": cookie, "package_offset": start, "package_size": pkg_len, "python_version": format!("{maj}.{min}"),
        "python_library": pylib, "entry_scripts": scripts, "pyz_archives": pyz, "runtime_options": options,
        "encrypted": encrypted, "entries": entries,
    });
    rep.coverage = Coverage::complete(toc_len as u64);
    Ok(rep)
}
