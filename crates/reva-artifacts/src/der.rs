//! DER mínimo: TLV, OIDs, nombres X.500, certificados X.509 y PKCS#7 SignedData.

use crate::util::{sha1, sha256};
use serde::Serialize;

#[derive(Debug, Clone, Copy)]
pub struct Tlv<'a> {
    pub tag: u8,
    pub body: &'a [u8],
    /// TLV completo (cabecera + cuerpo).
    pub raw: &'a [u8],
}

/// Lee un TLV al principio de `b`; devuelve el TLV y el resto.
pub fn tlv(b: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let tag = *b.first()?;
    let l0 = *b.get(1)?;
    let (len, hdr) = if l0 & 0x80 == 0 {
        (usize::from(l0), 2)
    } else {
        let n = usize::from(l0 & 0x7f);
        if n == 0 || n > 4 {
            return None;
        }
        let mut l = 0usize;
        for i in 0..n {
            l = (l << 8) | usize::from(*b.get(2 + i)?);
        }
        (l, 2 + n)
    };
    let end = hdr.checked_add(len)?;
    let body = b.get(hdr..end)?;
    Some((
        Tlv {
            tag,
            body,
            raw: b.get(..end)?,
        },
        b.get(end..)?,
    ))
}

/// Hijos de un TLV construido (SEQUENCE, SET, [n]).
pub fn children(b: &[u8]) -> Vec<Tlv<'_>> {
    let mut v = Vec::new();
    let mut rest = b;
    while !rest.is_empty() {
        match tlv(rest) {
            Some((t, r)) => {
                v.push(t);
                rest = r;
            }
            None => break,
        }
        if v.len() > 10_000 {
            break;
        }
    }
    v
}

pub fn oid(b: &[u8]) -> String {
    let mut parts: Vec<u64> = Vec::new();
    let mut v = 0u64;
    for (i, &c) in b.iter().enumerate() {
        v = (v << 7) | u64::from(c & 0x7f);
        if c & 0x80 == 0 {
            if i == 0 || parts.is_empty() {
                let (a, bb) = if v < 40 {
                    (0, v)
                } else if v < 80 {
                    (1, v - 40)
                } else {
                    (2, v - 80)
                };
                parts.push(a);
                parts.push(bb);
            } else {
                parts.push(v);
            }
            v = 0;
        }
    }
    parts
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

pub fn oid_name(o: &str) -> &str {
    match o {
        "2.5.4.3" => "CN",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.5" => "serialNumber",
        "1.2.840.113549.1.9.1" => "emailAddress",
        "1.2.840.113549.1.1.1" => "rsaEncryption",
        "1.2.840.113549.1.1.5" => "sha1WithRSAEncryption",
        "1.2.840.113549.1.1.11" => "sha256WithRSAEncryption",
        "1.2.840.113549.1.1.12" => "sha384WithRSAEncryption",
        "1.2.840.113549.1.1.13" => "sha512WithRSAEncryption",
        "1.2.840.10045.2.1" => "ecPublicKey",
        "1.2.840.10045.4.3.2" => "ecdsa-with-SHA256",
        "1.2.840.10045.4.3.3" => "ecdsa-with-SHA384",
        "1.3.14.3.2.26" => "sha1",
        "2.16.840.1.101.3.4.2.1" => "sha256",
        "2.16.840.1.101.3.4.2.2" => "sha384",
        "2.16.840.1.101.3.4.2.3" => "sha512",
        "1.2.840.113549.1.7.2" => "signedData",
        "1.2.840.113549.1.7.1" => "data",
        "1.3.6.1.4.1.311.2.1.4" => "SpcIndirectDataContent",
        "1.3.6.1.4.1.311.2.1.15" => "SpcPeImageData",
        "1.2.840.113549.1.9.16.2.14" => "timeStampToken",
        "1.3.6.1.4.1.311.3.3.1" => "msCounterSignature (RFC3161)",
        "1.2.840.113549.1.9.6" => "counterSignature",
        _ => o,
    }
}

fn string_value(t: &Tlv) -> String {
    match t.tag {
        0x1e => {
            // BMPString (UTF-16BE)
            let u: Vec<u16> = t
                .body
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&u)
        }
        _ => String::from_utf8_lossy(t.body).into_owned(),
    }
}

/// Nombre X.500 como `CN=…, O=…, C=…`.
pub fn name(seq: &[u8]) -> String {
    let mut parts = Vec::new();
    for set in children(seq) {
        for atv in children(set.body) {
            let kv = children(atv.body);
            if let (Some(k), Some(v)) = (kv.first(), kv.get(1)) {
                parts.push(format!("{}={}", oid_name(&oid(k.body)), string_value(v)));
            }
        }
    }
    parts.join(", ")
}

fn time(t: &Tlv) -> String {
    let s = String::from_utf8_lossy(t.body).into_owned();
    // UTCTime YYMMDDhhmmssZ o GeneralizedTime YYYYMMDDhhmmssZ
    let (y, rest) = if t.tag == 0x17 && s.len() >= 12 {
        let yy: u32 = s.get(..2).and_then(|x| x.parse().ok()).unwrap_or(0);
        (
            if yy >= 50 { 1900 + yy } else { 2000 + yy },
            s.get(2..).unwrap_or(""),
        )
    } else if s.len() >= 14 {
        (
            s.get(..4).and_then(|x| x.parse().ok()).unwrap_or(0),
            s.get(4..).unwrap_or(""),
        )
    } else {
        return s;
    };
    let g = |a: usize| rest.get(a..a + 2).unwrap_or("00");
    format!("{y:04}-{}-{}T{}:{}:{}Z", g(0), g(2), g(4), g(6), g(8))
}

#[derive(Debug, Clone, Serialize)]
pub struct Cert {
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub not_before: String,
    pub not_after: String,
    pub signature_algorithm: String,
    pub public_key_algorithm: String,
    pub sha1: String,
    pub sha256: String,
    pub self_signed: bool,
}

/// X.509 Certificate (DER).
pub fn cert(der: &[u8]) -> Option<Cert> {
    let (top, _) = tlv(der)?;
    let parts = children(top.body);
    let tbs = parts.first()?;
    let alg = parts
        .get(1)
        .and_then(|a| {
            children(a.body)
                .first()
                .map(|o| oid_name(&oid(o.body)).to_string())
        })
        .unwrap_or_default();
    let mut f = children(tbs.body).into_iter();
    let mut first = f.next()?;
    if first.tag == 0xa0 {
        first = f.next()?; // version
    }
    let serial = crate::util::hex(first.body);
    let _sigalg = f.next()?;
    let issuer = name(f.next()?.body);
    let validity = children(f.next()?.body);
    let subject = name(f.next()?.body);
    let spki = f.next()?;
    let pk_alg = children(spki.body)
        .first()
        .and_then(|a| {
            children(a.body)
                .first()
                .map(|o| oid_name(&oid(o.body)).to_string())
        })
        .unwrap_or_default();
    Some(Cert {
        self_signed: subject == issuer,
        subject,
        issuer,
        serial,
        not_before: validity.first().map(time).unwrap_or_default(),
        not_after: validity.get(1).map(time).unwrap_or_default(),
        signature_algorithm: alg,
        public_key_algorithm: pk_alg,
        sha1: sha1(top.raw),
        sha256: sha256(top.raw),
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SignedData {
    pub content_type: String,
    pub digest_algorithms: Vec<String>,
    pub certificates: Vec<Cert>,
    pub signer_count: usize,
    /// Para Authenticode: algoritmo y digest del fichero firmado.
    pub authenticode_digest: Option<(String, String)>,
    pub has_timestamp: bool,
}

/// PKCS#7 ContentInfo con SignedData.
pub fn signed_data(der: &[u8]) -> Option<SignedData> {
    let (ci, _) = tlv(der)?;
    let ci = children(ci.body);
    if oid(ci.first()?.body) != "1.2.840.113549.1.7.2" {
        return None;
    }
    let explicit = ci.get(1)?;
    let (sd, _) = tlv(explicit.body)?;
    let mut it = children(sd.body).into_iter();
    let _version = it.next()?;
    let digest_algorithms: Vec<String> = children(it.next()?.body)
        .iter()
        .filter_map(|a| {
            children(a.body)
                .first()
                .map(|o| oid_name(&oid(o.body)).to_string())
        })
        .collect();
    let content = it.next()?;
    let cparts = children(content.body);
    let content_type = cparts
        .first()
        .map(|o| oid_name(&oid(o.body)).to_string())
        .unwrap_or_default();
    // SpcIndirectDataContent: … DigestInfo { AlgorithmIdentifier, OCTET STRING digest }
    let mut authenticode_digest = None;
    if content_type == "SpcIndirectDataContent" {
        if let Some(inner) = cparts.get(1).and_then(|c| tlv(c.body)).map(|x| x.0) {
            let f = children(inner.body);
            if let Some(di) = f.get(1) {
                let d = children(di.body);
                let alg = d
                    .first()
                    .and_then(|a| {
                        children(a.body)
                            .first()
                            .map(|o| oid_name(&oid(o.body)).to_string())
                    })
                    .unwrap_or_default();
                let dig = d
                    .get(1)
                    .map(|x| crate::util::hex(x.body))
                    .unwrap_or_default();
                authenticode_digest = Some((alg, dig));
            }
        }
    }
    let mut certificates = Vec::new();
    let mut signer_count = 0;
    let mut has_timestamp = false;
    for t in it {
        match t.tag {
            0xa0 => {
                for c in children(t.body) {
                    if let Some(x) = cert(c.raw) {
                        certificates.push(x);
                    }
                }
            }
            0x31 => {
                let signers = children(t.body);
                signer_count = signers.len();
                has_timestamp = signers.iter().any(|s| {
                    let txt = crate::util::hex(s.body);
                    // OIDs de sello de tiempo (unauthenticated attributes)
                    txt.contains("2b0601040182370303")
                        || txt.contains("2a864886f70d010906")
                        || txt.contains("2a864886f70d0109100e")
                });
            }
            _ => {}
        }
    }
    Some(SignedData {
        content_type,
        digest_algorithms,
        certificates,
        signer_count,
        authenticode_digest,
        has_timestamp,
    })
}
