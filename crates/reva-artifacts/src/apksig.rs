//! Firmas de APK: v1 (JAR, META-INF), v2, v3 y v3.1 (APK Signing Block).

use crate::util::{is_zip, read_zip, rfind, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

const BLOCK_MAGIC: &[u8] = b"APK Sig Block 42";

pub fn sniff(i: &Input) -> bool {
    is_zip(&i.bytes)
        && (i.ext() == "apk"
            || i.ext() == "aab"
            || crate::util::find(&i.bytes, b"AndroidManifest.xml").is_some())
}

/// Offset del directorio central (EOCD).
fn cd_offset(b: &[u8]) -> Option<usize> {
    let from = b.len().saturating_sub(65_557);
    let e = from + rfind(b.get(from..)?, b"PK\x05\x06")?;
    let mut r = Rd::at(b, e + 16);
    Some(r.u32le()? as usize)
}

/// Secuencia con prefijo de longitud u32.
fn lp<'a>(r: &mut Rd<'a>) -> Option<&'a [u8]> {
    let n = r.u32le()? as usize;
    r.bytes(n)
}

fn seq(b: &[u8]) -> Vec<&[u8]> {
    let mut r = Rd::new(b);
    let mut v = Vec::new();
    while r.left() >= 4 {
        let Some(x) = lp(&mut r) else { break };
        v.push(x);
        if v.len() > 256 {
            break;
        }
    }
    v
}

fn sig_alg(id: u32) -> &'static str {
    match id {
        0x0101 => "RSASSA-PSS SHA2-256",
        0x0102 => "RSASSA-PSS SHA2-512",
        0x0103 => "RSASSA-PKCS1-v1_5 SHA2-256",
        0x0104 => "RSASSA-PKCS1-v1_5 SHA2-512",
        0x0201 => "ECDSA SHA2-256",
        0x0202 => "ECDSA SHA2-512",
        0x0301 => "DSA SHA2-256",
        0x0421 => "RSASSA-PKCS1-v1_5 SHA2-256 (verity)",
        0x0423 => "ECDSA SHA2-256 (verity)",
        0x0425 => "DSA SHA2-256 (verity)",
        _ => "?",
    }
}

/// Firmantes de un bloque v2/v3.
fn signers(v: &[u8], v3: bool) -> Vec<Value> {
    let mut out = Vec::new();
    let mut r = Rd::new(v);
    let Some(list) = lp(&mut r) else { return out };
    for s in seq(list) {
        let mut sr = Rd::new(s);
        let Some(signed) = lp(&mut sr) else { continue };
        let (min_sdk, max_sdk) = if v3 {
            (sr.u32le(), sr.u32le())
        } else {
            (None, None)
        };
        let sigs = lp(&mut sr).map(seq).unwrap_or_default();
        let mut d = Rd::new(signed);
        let digests = lp(&mut d).map(seq).unwrap_or_default();
        let certs = lp(&mut d).map(seq).unwrap_or_default();
        let algs: Vec<&str> = digests
            .iter()
            .filter_map(|x| x.get(..4))
            .map(|a| sig_alg(u32::from_le_bytes([a[0], a[1], a[2], a[3]])))
            .collect();
        let sig_algs: Vec<&str> = sigs
            .iter()
            .filter_map(|x| x.get(..4))
            .map(|a| sig_alg(u32::from_le_bytes([a[0], a[1], a[2], a[3]])))
            .collect();
        let parsed: Vec<Value> = certs
            .iter()
            .map(|c| {
                crate::der::cert(c)
                    .map(|c| json!(c))
                    .unwrap_or(json!({ "error": "certificado ilegible" }))
            })
            .collect();
        // v3: el signed data incluye min/max sdk y atributos (rotación de clave).
        let mut rotation = false;
        if v3 {
            let _ = (d.u32le(), d.u32le());
            if let Some(attrs) = lp(&mut d) {
                rotation = seq(attrs)
                    .iter()
                    .any(|a| a.get(..4) == Some(&0x3ba0_6f8c_u32.to_le_bytes()));
            }
        }
        out.push(json!({ "certificates": parsed, "digest_algorithms": algs, "signature_algorithms": sig_algs, "min_sdk": min_sdk, "max_sdk": max_sdk, "key_rotation": rotation }));
    }
    out
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let mut rep = Report::new("apk_signature", "", Value::Null);
    // v1
    let files = read_zip(
        b,
        &|n| {
            n.starts_with("META-INF/")
                && [".RSA", ".DSA", ".EC", ".SF"]
                    .iter()
                    .any(|e| n.to_ascii_uppercase().ends_with(e))
        },
        4 << 20,
    )?;
    let mut v1 = Vec::new();
    for f in &files {
        let up = f.name.to_ascii_uppercase();
        if up.ends_with(".RSA") || up.ends_with(".DSA") || up.ends_with(".EC") {
            let sd = f.data.as_deref().and_then(crate::der::signed_data);
            v1.push(json!({ "file": f.name, "signed_data": sd }));
        }
    }
    let sf_v2_marker = files
        .iter()
        .filter(|f| f.name.to_ascii_uppercase().ends_with(".SF"))
        .any(|f| {
            f.data
                .as_deref()
                .is_some_and(|d| crate::util::find(d, b"X-Android-APK-Signed:").is_some())
        });
    // Bloque de firmas
    let mut blocks: Vec<Value> = Vec::new();
    let mut v2 = Vec::new();
    let mut v3 = Vec::new();
    let mut v31 = Vec::new();
    let mut has_stamp = false;
    if let Some(cd) = cd_offset(b) {
        if cd >= 24 && b.get(cd - 16..cd) == Some(BLOCK_MAGIC) {
            let size =
                u64::from_le_bytes(b[cd - 24..cd - 16].try_into().unwrap_or([0; 8])) as usize;
            let start = cd
                .checked_sub(size + 8)
                .ok_or("tamaño de bloque inválido")?;
            rep = rep.loc(Location::at_offset(start as u64).fact("APK Signing Block"));
            let mut r = Rd::at(b, start + 8);
            while r.pos < cd - 24 {
                let (Some(len), Some(id)) = (r.u64le(), r.u32le()) else {
                    break;
                };
                if len < 4 {
                    break;
                }
                let Some(v) = r.bytes(len as usize - 4) else {
                    break;
                };
                let name = match id {
                    0x7109_871a => "v2",
                    0xf053_68c0 => "v3",
                    0x1b93_ad61 => "v3.1",
                    0x4272_6577 => "padding",
                    0x6dff_800d => "source_stamp",
                    0x2146_444e => "play_metadata",
                    0x504b_4453 => "dependencies_info",
                    0x7108_7a1b => "frosting",
                    _ => "unknown",
                };
                blocks.push(json!({ "id": format!("{id:#010x}"), "name": name, "size": v.len() }));
                match id {
                    0x7109_871a => v2 = signers(v, false),
                    0xf053_68c0 => v3 = signers(v, true),
                    0x1b93_ad61 => v31 = signers(v, true),
                    0x6dff_800d => has_stamp = true,
                    _ => {}
                }
            }
        }
    }
    let schemes: Vec<&str> = [
        (!v1.is_empty(), "v1"),
        (!v2.is_empty(), "v2"),
        (!v3.is_empty(), "v3"),
        (!v31.is_empty(), "v3.1"),
    ]
    .iter()
    .filter(|x| x.0)
    .map(|x| x.1)
    .collect();
    if schemes.is_empty() {
        rep = rep.limit("unsigned", "no se encontraron firmas v1/v2/v3");
    }
    let first_cert = v3
        .first()
        .or(v2.first())
        .and_then(|s| s["certificates"].get(0))
        .cloned()
        .or_else(|| {
            v1.first()
                .and_then(|x| x["signed_data"]["certificates"].get(0))
                .cloned()
        });
    rep.summary = format!(
        "APK firmado con {}{}",
        if schemes.is_empty() {
            "—".into()
        } else {
            schemes.join(", ")
        },
        first_cert
            .as_ref()
            .and_then(|c| c["subject"].as_str())
            .map(|s| format!(" — {s}"))
            .unwrap_or_default()
    );
    rep.data = json!({
        "schemes": schemes, "v1": v1, "v1_declares_v2": sf_v2_marker, "v2": v2, "v3": v3, "v3_1": v31,
        "source_stamp": has_stamp, "signing_block": blocks, "signer_certificate": first_cert,
    });
    rep.coverage = Coverage::complete(1);
    Ok(rep.limit(
        "not_verified",
        "las firmas y digests se decodifican pero no se verifican criptográficamente",
    ))
}
