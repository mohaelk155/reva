//! Módulos del kernel Linux (.ko): .modinfo, CRCs de __versions,
//! .gnu.linkonce.this_module y firma anexada.

use crate::util::{cstr_at, Rd};
use crate::{Input, Report};
use goblin::elf::Elf;
use reva_core::evidence::Location;
use serde_json::{json, Value};

const SIG_MAGIC: &[u8] = b"~Module signature appended~\n";

pub fn sniff(i: &Input) -> bool {
    i.bytes.starts_with(b"\x7fELF") && crate::util::section(&i.bytes, &[".modinfo"]).is_some()
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let e = Elf::parse(b).map_err(|e| format!("ELF inválido: {e}"))?;
    let mut rep = Report::new("kernel_module", "", Value::Null);
    if e.header.e_type != goblin::elf::header::ET_REL {
        rep = rep.limit(
            "not_relocatable",
            "no es ET_REL: los .ko son objetos reubicables",
        );
    }
    let modinfo = crate::util::section(b, &[".modinfo"]).ok_or("sin sección .modinfo")?;
    let mut info: Vec<(String, String)> = Vec::new();
    for part in modinfo.split(|&c| c == 0) {
        if let Some((k, v)) = std::str::from_utf8(part)
            .ok()
            .and_then(|s| s.split_once('='))
        {
            info.push((k.to_string(), v.to_string()));
        }
    }
    let get = |k: &str| info.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let all = |k: &str| {
        info.iter()
            .filter(|(a, _)| a == k)
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>()
    };
    // __versions: entradas { unsigned long crc; char name[64 - sizeof(long)]; }
    let mut versions = Vec::new();
    if let Some(v) = crate::util::section(b, &["__versions"]) {
        let is64 = e.is_64;
        let entry = 64;
        for ch in v.chunks_exact(entry) {
            let mut r = Rd::new(ch);
            let crc = if is64 {
                r.u64le().unwrap_or(0)
            } else {
                u64::from(r.u32le().unwrap_or(0))
            };
            let name = cstr_at(ch, if is64 { 8 } else { 4 }, 60).unwrap_or_default();
            versions.push(json!({ "symbol": name, "crc": format!("{crc:#010x}") }));
        }
    }
    // this_module: struct module con el nombre en un offset que depende de la versión;
    // buscamos el nombre del módulo dentro de la sección.
    let this = crate::util::section(b, &[".gnu.linkonce.this_module"]);
    let name = get("name").or_else(|| {
        this.and_then(|t| {
            crate::util::ascii_strings(t, 2, 4)
                .into_iter()
                .next()
                .map(|x| x.1)
        })
    });
    let undefined: Vec<String> = e
        .syms
        .iter()
        .filter(|s| s.st_shndx == 0 && s.st_name != 0)
        .filter_map(|s| e.strtab.get_at(s.st_name).map(str::to_string))
        .collect();
    // Firma: ... PKCS#7 | struct module_signature (12 bytes) | magic
    let mut signature = Value::Null;
    if b.ends_with(SIG_MAGIC) {
        let ms = b.len() - SIG_MAGIC.len() - 12;
        if let Some(h) = b.get(ms..ms + 12) {
            let sig_len = u32::from_be_bytes([h[8], h[9], h[10], h[11]]) as usize;
            let algo = ["unspec", "rsa", "dsa", "ecdsa"]
                .get(usize::from(h[0]))
                .copied()
                .unwrap_or("?");
            let hash = [
                "md4", "md5", "sha1", "rmd160", "sha256", "sha384", "sha512", "sha224", "rmd128",
                "rmd256", "rmd320", "wp256", "wp384", "wp512", "tgr128", "tgr160", "tgr192", "sm3",
            ]
            .get(usize::from(h[1]))
            .copied()
            .unwrap_or("?");
            let id = match h[2] {
                0 => "PGP",
                1 => "X.509",
                2 => "PKCS#7",
                _ => "?",
            };
            let sig = ms.checked_sub(sig_len).and_then(|s| b.get(s..ms));
            let sd = sig.and_then(crate::der::signed_data);
            signature = json!({ "present": true, "algorithm": algo, "hash": hash, "id_type": id, "signature_length": sig_len, "pkcs7": sd });
            rep = rep.loc(Location::at_offset(ms as u64).fact("struct module_signature"));
        }
    } else {
        signature = json!({ "present": false });
    }
    rep.summary = format!(
        "módulo {} ({}), {} CRCs, {}",
        name.clone().unwrap_or_else(|| "?".into()),
        get("license").unwrap_or_else(|| "sin licencia".into()),
        versions.len(),
        if signature["present"] == json!(true) {
            "firmado"
        } else {
            "sin firma"
        }
    );
    rep.data = json!({
        "name": name, "license": get("license"), "author": all("author"), "description": get("description"),
        "version": get("version"), "srcversion": get("srcversion"), "vermagic": get("vermagic"),
        "depends": get("depends").map(|d| d.split(',').filter(|x| !x.is_empty()).map(str::to_string).collect::<Vec<_>>()).unwrap_or_default(),
        "intree": get("intree"), "retpoline": get("retpoline"), "aliases": all("alias"), "parameters": all("parm"),
        "modinfo": info.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "versions": versions, "this_module_present": this.is_some(), "undefined_symbols": undefined.len(),
        "signature": signature,
    });
    Ok(rep)
}
